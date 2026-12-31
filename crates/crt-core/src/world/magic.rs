//! Known spells use the physical world for visibility, interception and
//! damage. Preview performs the same checks without paying energy or drawing.

mod arcana;
mod chain;
mod displacement;
mod effects;
mod hit_effects;
mod impact;
mod progression;
mod rites;
mod teaching;
pub(super) use teaching::{experience_for_level, experience_modifier};
mod summons;
mod targeting;
mod terrain;
use super::{
    disturbed::{Disturbed, WorkSpan},
    Outcome, World,
};
use crate::crafting::RecipeCatalog;
use crate::{
    random::Random, BodyPart, DamageReport, DamageUnit, MonsterAttitude, Point, Side, Spell,
    SpellEffect, SpellEnergy,
};
use anyhow::{ensure, Context, Result};
pub use effects::SpellStatus;
pub(super) use progression::level_for_experience;
pub use progression::SpellProgress;
pub(in crate::world) use rites::Conjured;
pub use rites::SpellReach;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
pub(super) use summons::{phantom, Summon};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Magic {
    rules: u64,
    intelligence: u8,
    known: BTreeMap<String, u8>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    studied: BTreeMap<String, String>,
    mana: u32,
    remainder: u64,
    rolls: Random,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    progression: Option<progression::Progress>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    allies: BTreeMap<u32, Vec<SpellStatus>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[cfg(not(test))]
    creations: BTreeMap<u64, SpellStatus>,
    #[cfg(test)]
    pub(in crate::world) creations: BTreeMap<u64, SpellStatus>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    terrain: BTreeMap<String, Vec<terrain::Alteration>>,
    /// The gate that the current translocation goes to.
    #[serde(skip)]
    gate: Option<crate::TranslocatorLocation>,
    /// A silent bash makes no noise.
    #[serde(skip)]
    quiet: bool,
}

/// The six practice options for a spell the survivor already knows.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SpellPracticeDuration {
    #[default]
    HalfHour,
    OneHour,
    TwoHours,
    FourHours,
    EightHours,
    UntilLevel,
}

impl SpellPracticeDuration {
    pub const ALL: [Self; 6] = [
        Self::HalfHour,
        Self::OneHour,
        Self::TwoHours,
        Self::FourHours,
        Self::EightHours,
        Self::UntilLevel,
    ];

    /// The level goal has no time limit. Timed choices are amounts of
    /// work, with the number of turns depending on the reader's speed.
    pub(in crate::world) fn work(self) -> Option<u32> {
        match self {
            Self::HalfHour => Some(180_000),
            Self::OneHour => Some(360_000),
            Self::TwoHours => Some(720_000),
            Self::FourHours => Some(1_440_000),
            Self::EightHours => Some(2_880_000),
            Self::UntilLevel => None,
        }
    }
}

/// An active BN reading before the first action in the imported world.
/// `moves` is an estimate at the current speed, rounded to whole turns.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct PendingSpellStudy<'a> {
    pub spell: &'a str,
    pub required: u32,
    pub remaining: u32,
    /// Zero when the finish condition is a promotion, with no fixed time.
    pub moves: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub practice: Option<crate::NativeSpellPractice>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct SpellPreview {
    pub level: u8,
    pub target: Point,
    pub impact: Point,
    pub range: u16,
    pub radius: u16,
    pub power: (i32, i32),
    pub energy: SpellEnergy,
    pub cost: u32,
    pub moves: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress: Option<SpellProgress>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blood_part: Option<BodyPart>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct SpellHit {
    pub position: Point,
    pub monster: String,
    pub damage: DamageReport,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub additional_damage: Vec<DamageReport>,
    pub killed: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct SpellReport {
    pub cast: SpellPreview,
    pub power: i32,
    /// The spells that a random list cast, in their order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub drawn: Vec<String>,
    pub hits: Vec<SpellHit>,
    pub healed: u16,
    pub success: bool,
    pub experience: u32,
    pub self_damage: u16,
}

pub(super) fn maximum_mana(intelligence: u8) -> u32 {
    (2 + u32::from(intelligence)) * 100
}
pub(super) fn experience_limit(spell: &Spell) -> u32 {
    progression::threshold(spell.level_cap)
}
/// BN stores exact XP, including progress between two levels.
pub(super) fn spell_level(spell: &Spell, xp: u32) -> u8 {
    level_for_experience(xp).min(spell.level_cap)
}

/// The book and the instructor start from the same raw learning cost.
/// Apply the action's speed or tuition adjustments only after truncation.
pub(super) fn learning_moves(difficulty: u8, intelligence: u8, skill: u8) -> u32 {
    let modifier =
        1. + f64::from(difficulty) * 8. / f64::from(intelligence.max(1)) + f64::from(skill) / 10.;
    (180_000. * modifier) as u32
}

impl Magic {
    /// The spell book of a body that knows nothing, in the same game.
    pub(in crate::world) fn for_body(&self) -> Self {
        let mut next = self.clone();
        next.known.clear();
        next.studied.clear();
        next.mana = 0;
        next.remainder = 0;
        next.progression = next.progression.map(|_| Default::default());
        next
    }

    /// What spells did to the world stays where it is when the body changes.
    pub(in crate::world) fn keep_world(&mut self, current: &Self) {
        self.allies.clone_from(&current.allies);
        self.creations.clone_from(&current.creations);
        self.terrain.clone_from(&current.terrain);
    }
}

impl Magic {
    fn maximum(&self) -> u32 {
        maximum_mana(self.intelligence)
    }
}

impl<'a> World<'a> {
    pub fn enable_magic(&mut self, intelligence: u8, known: &[(&str, u8)]) -> Result<()> {
        ensure!(
            self.magic.is_none()
                && self.combat_enabled()
                && self.elapsed_moves == 0
                && self.hp > 0
                && self.stat_range().contains(&intelligence),
            "magic requires a new combat survivor"
        );
        let data = self.map.catalog();
        let mut spells = BTreeMap::new();
        for &(id, level) in known {
            let spell = data.playable_spell(id, |wave| self.in_wave(wave));
            ensure!(
                spell.is_some_and(|s| level <= s.level_cap)
                    && spells.insert(id.to_owned(), level).is_none(),
                "unsupported, duplicate or over-level spell {id}"
            );
        }
        let mut state = Magic {
            rules: data.magic_hash(|wave| self.in_wave(wave))?,
            intelligence,
            known: spells,
            studied: BTreeMap::new(),
            mana: 0,
            remainder: 0,
            progression: None,
            allies: BTreeMap::new(),
            creations: BTreeMap::new(),
            terrain: BTreeMap::new(),
            gate: None,
            quiet: false,
            rolls: Random(self.combat.0 ^ 0x6d61_6769_635f_726e),
        };
        if data.spell_progression() {
            state.initialize_progression()
        }
        state.mana = state.maximum();
        self.magic = Some(state);
        if self.mana_bonuses_enabled() {
            let full = self.max_mana();
            self.magic.as_mut().expect("enabled").mana = full;
        }
        Ok(())
    }
    pub(super) fn import_magic(
        &mut self,
        intelligence: u8,
        spells: &BTreeMap<String, u32>,
        mana: Option<u32>,
    ) -> Result<()> {
        let mut known = Vec::new();
        for (id, &xp) in spells {
            let spell = self.spell(id).context("missing imported spell")?;
            ensure!(xp <= experience_limit(spell), "invalid imported spell XP");
            let level = spell_level(spell, xp);
            known.push((id.as_str(), level));
        }
        self.enable_magic(intelligence, &known)?;
        let state = self.magic.as_mut().expect("enabled");
        if let Some(mana) = mana {
            ensure!(mana <= state.maximum(), "invalid imported mana");
            state.mana = mana;
        }
        state
            .progression
            .as_mut()
            .context("missing spell progression")?
            .xp
            .clone_from(spells);
        Ok(())
    }

    pub fn can_read_spellbook(&self) -> bool {
        self.magic_enabled()
            && (!self.spell_progression()
                || self.light_at(self.player) > 1
                || self.has_spell_effect("dark_sight"))
    }

    /// Study or practice from a physical manual. Only completed lessons grant a new spell.
    pub fn study_spell(&mut self, book_id: u64, id: &str) -> Result<bool> {
        if self.book_practice_enabled() && self.learned_spell_level(id).is_some() {
            return self.practice_from_book(book_id, id, SpellPracticeDuration::default());
        }
        let item = self
            .instance(book_id)
            .filter(|it| it.position.is_none())
            .context("carry the spellbook")?;
        let data = self.map.catalog();
        let def = data
            .definition_for_item(item.kind)
            .context("unknown spellbook")?;
        ensure!(data.spell(id).is_some(), "unknown spell");
        self.ensure_focus()?;
        ensure!(
            self.hp > 0
                && self.can_study_spell(id)
                && self.can_read_spellbook()
                && def.teaches_spells.iter().any(|s| s == id),
            "cannot learn this spell"
        );
        let moves = self.spell_study_time(id).context("unavailable spell")?;
        self.read_spell_chapter(book_id, id, WorkSpan::new(self.elapsed_moves, moves))
    }

    pub(super) fn read_spell_chapter(
        &mut self,
        book_id: u64,
        id: &str,
        mut span: WorkSpan,
    ) -> Result<bool> {
        let data = self.map.catalog();
        let spell = data.spell(id).context("unknown spell")?;
        let book = self.instance(book_id).context("unknown spellbook")?;
        let def = data
            .definition_for_item(book.kind)
            .context("unknown spellbook")?;
        let before = self.elapsed_moves;
        let practice = self.learned_spell_level(id).is_some();
        let read = self.read_chapter(&mut span)?;
        let learned = read && self.can_read_spellbook();
        if practice {
            // Whole turns since the start, less those of the earlier parts.
            let turns = |to: u64| (to - span.began()) / 100;
            self.practice_spell(spell, turns(self.elapsed_moves) - turns(before));
        } else if learned {
            let state = self.magic.as_mut().expect("magic enabled");
            state.known.insert(id.to_owned(), 0);
            if let Some(p) = &mut state.progression {
                p.xp.insert(id.to_owned(), 0);
                p.study_moves.insert(id.to_owned(), span.moves());
            }
            state.studied.insert(id.to_owned(), def.id.clone());
            self.finish_spellbook(id, span.began(), span.moves())?;
        }
        // Without light the whole time has passed for nothing.
        if !read {
            self.pause_work(Disturbed::Spell {
                book: book_id,
                spell: id.to_owned(),
                span,
            });
        }
        Ok(learned)
    }

    pub fn magic_enabled(&self) -> bool {
        self.magic.is_some()
    }
    pub fn mana(&self) -> u32 {
        self.magic
            .as_ref()
            .map_or(0, |s| s.mana.min(self.max_mana()))
    }
    pub(super) fn save_magic(&self) -> Option<Magic> {
        let mut state = self.magic.clone()?;
        state.mana = self.mana();
        state.terrain.retain(|zone, changes| {
            if let Some(map) = self.zone_map(zone) {
                changes.retain(|change| map.spell_changed(change.tile));
            }
            !changes.is_empty()
        });
        Some(state)
    }
    fn mana_bonuses_enabled(&self) -> bool {
        self.in_wave(super::gates::MAGIC_MANA_BONUSES)
    }

    fn mana_perk_factors(&self) -> (f32, i32, f64) {
        let mut mult = 1_f32;
        let mut add = 0_i32;
        let mut regen = 1_f64;
        let mut fold = |m: &crate::Mutation| {
            mult *= m.mana.multiplier.unwrap_or(1.);
            add = add.saturating_add(m.mana.modifier);
            if let Some(r) = m.mana.regen_multiplier {
                regen *= f64::from(r);
            }
        };
        #[cfg(feature = "lua")]
        if self.rpg_traits_enabled() {
            self.rpg_mutations().for_each(&mut fold);
            return (mult, add, regen);
        }
        self.mutations().for_each(&mut fold);
        (mult, add, regen)
    }

    pub fn max_mana(&self) -> u32 {
        let Some(magic) = &self.magic else {
            return 0;
        };
        if self.mana_bonuses_enabled() {
            let base = f64::from(maximum_mana(self.spell_intelligence()));
            let (mult, add, _) = self.mana_perk_factors();
            let natural = (base * f64::from(mult) + f64::from(add)).max(0.);
            let ench = self.relic_mana_cap(natural);
            return (natural + ench).clamp(0., f64::from(u32::MAX)) as u32;
        }
        #[cfg(feature = "lua")]
        if self.rpg_traits_enabled() {
            let base = maximum_mana(self.spell_intelligence());
            let (mult, add) = self.rpg_mutations().fold((1_f32, 0_i32), |(mult, add), m| {
                (
                    mult * m.perks.mana_multiplier.unwrap_or(1.),
                    add.saturating_add(m.perks.mana_modifier),
                )
            });
            return (base as f32 * mult + add as f32) as u32;
        }
        magic.maximum()
    }
    pub(in crate::world) fn learned_spell_level(&self, id: &str) -> Option<u8> {
        self.magic.as_ref()?.known.get(id).copied()
    }

    /// Teach spells granted by an installed bionic (`BN src/bionics.cpp:2930`).
    pub(in crate::world) fn learn_bionic_spells(&mut self, id: &str) {
        if !self.in_wave(super::gates::BIONIC_LEARNED_SPELLS) || self.magic.is_none() {
            return;
        }
        let entries: Vec<(String, u8)> = self
            .map
            .catalog()
            .bionic_learned_spells(id)
            .iter()
            .filter_map(|(spell_id, level)| {
                let spell = self.spell(spell_id)?;
                Some((spell_id.clone(), (*level).min(spell.level_cap)))
            })
            .collect();
        let Some(magic) = self.magic.as_mut() else {
            return;
        };
        for (spell_id, level) in entries {
            let slot = magic.known.entry(spell_id.clone()).or_insert(0);
            if level > *slot {
                *slot = level;
            }
            if let Some(progress) = magic.progression.as_mut() {
                let floor = progression::threshold(*slot);
                let xp = progress.xp.entry(spell_id).or_insert(0);
                if floor > *xp {
                    *xp = floor;
                }
            }
        }
    }

    /// Forget spells granted by a removed bionic unless another installed
    /// bionic still grants them (`BN src/bionics.cpp:2982-2990`).
    pub(in crate::world) fn forget_bionic_spells(&mut self, removed_id: &str) {
        if !self.in_wave(super::gates::BIONIC_LEARNED_SPELLS) || self.magic.is_none() {
            return;
        }
        let data = self.map.catalog();
        let removed: Vec<String> = data
            .bionic_learned_spells(removed_id)
            .iter()
            .map(|(s, _)| s.clone())
            .collect();
        if removed.is_empty() {
            return;
        }
        let kept: std::collections::BTreeSet<&str> = self
            .installed_bionics()
            .flat_map(|(b, _)| data.bionic_learned_spells(&b.id))
            .map(|(s, _)| s.as_str())
            .collect();
        let Some(magic) = self.magic.as_mut() else {
            return;
        };
        for spell_id in removed {
            if kept.contains(spell_id.as_str()) {
                continue;
            }
            magic.known.remove(&spell_id);
            magic.studied.remove(&spell_id);
            if let Some(progress) = magic.progression.as_mut() {
                progress.xp.remove(&spell_id);
                progress.study_moves.remove(&spell_id);
            }
        }
    }

    pub fn known_spells(&self) -> impl Iterator<Item = (&'a Spell, u8)> + '_ {
        self.magic
            .iter()
            .flat_map(|s| s.known.iter())
            .map(|(id, &level)| (self.spell(id).expect("known spell"), level))
    }
    // Use the same thousandths for every class in a new RPG session. A
    // promotion can change the rate without losing or inflating partial mana.
    fn mana_rate(&self, maximum: u32) -> (u64, u64) {
        let (rate, period) = self.map.catalog().mana_rate(maximum);
        if self.mana_bonuses_enabled() {
            let (_, _, factor) = self.mana_perk_factors();
            let natural = (f64::from(rate) * factor).max(0.);
            let ench = self.relic_mana_regen(natural / period as f64) * period as f64;
            let scaled = ((natural + ench).max(0.) * 1000.)
                .clamp(0., (u64::MAX / 2) as f64)
                .round() as u64;
            return (scaled, period * 1000);
        }
        #[cfg(feature = "lua")]
        if self.rpg_traits_enabled() {
            let factor: f64 = self
                .rpg_mutations()
                .filter_map(|m| m.perks.mana_regen_multiplier)
                .map(f64::from)
                .product();
            return (
                (f64::from(rate) * factor * 1000.).round() as u64,
                period * 1000,
            );
        }
        (u64::from(rate), period)
    }
    pub(super) fn clamp_mana(&mut self) {
        let maximum = self.max_mana();
        if let Some(state) = self.magic.as_mut().filter(|s| s.mana >= maximum) {
            state.mana = maximum;
            state.remainder = 0;
        }
    }

    pub(super) fn regenerate_mana(&mut self, turns: u64) {
        if self.magic.is_none() {
            return;
        }
        let max = self.max_mana();
        let (rate, period) = self.mana_rate(max);
        let s = self.magic.as_mut().expect("enabled");
        let total = s.remainder.saturating_add(turns.saturating_mul(rate));
        s.mana = u64::from(s.mana)
            .saturating_add(total / period)
            .min(u64::from(max)) as u32;
        s.remainder = if s.mana == max { 0 } else { total % period };
    }

    fn spell_enemy(&self, p: Point) -> bool {
        self.zombies
            .iter()
            .any(|m| m.position == p && m.attitude(self.player) == MonsterAttitude::Attack)
    }

    fn spell_scale(&self, spell: &Spell, survivor: crate::Survivor) -> f64 {
        let mut delta = 0;
        for (scaled, value) in [
            (spell.scale_int, self.spell_intelligence()),
            (
                spell.rules.as_ref().is_some_and(|r| r.scale_per),
                self.perception(),
            ),
            (spell.scale_dex, survivor.dexterity),
            (spell.scale_str, survivor.strength),
        ] {
            if scaled {
                delta += i32::from(value) - 8;
            }
        }
        self.map.catalog().spell_stat_scale() * f64::from(delta)
    }
    pub fn preview_spell(&self, id: &str, target: Point) -> Result<SpellPreview> {
        let state = self.magic.as_ref().context("magic disabled")?;
        let &level = state.known.get(id).context("unknown spell")?;
        self.preview_spell_inner(id, level, target, true, true)
    }

    fn preview_spell_inner(
        &self,
        id: &str,
        level: u8,
        target: Point,
        pay_energy: bool,
        require_learned: bool,
    ) -> Result<SpellPreview> {
        ensure!(self.magic.is_some(), "magic disabled");
        let spell = self.spell(id).context("unknown spell")?;
        let level = if require_learned {
            level
        } else {
            level.min(spell.level_cap)
        };
        let range = spell.range(level);
        ensure!(
            self.hp > 0
                && self.map.at(target).is_some()
                && (self.distance_to(self.player, target) <= range)
                && self.can_see(target),
            "target out of sight or range"
        );
        let effect = spell.effect.context("unsupported spell effect")?;
        if spell.rules.as_ref().and_then(|r| r.field_kind()).is_some() {
            ensure!(
                self.arcana_enabled() && self.environment.is_some(),
                "spell requires an active environment"
            );
        }
        ensure!(self.valid_spell_chain(spell), "unavailable followup effect");
        if spell.flags.contains("SWAP_POS") && effect != SpellEffect::Blink {
            ensure!(self.swap_target(spell, target), "invalid swap target");
        }
        let valid = match effect {
            SpellEffect::Push | SpellEffect::Swap | SpellEffect::Dash => {
                self.displacement_target(spell, target)
            }
            SpellEffect::Attack(_) | SpellEffect::Wonder => {
                if spell.flags.contains("RANDOM_TARGET") {
                    !self.seeker_targets(spell, level).is_empty()
                        && (target == self.player || self.spell_enemy(target))
                } else if target == self.player {
                    spell.rules.is_some()
                        && (spell.targets.contains("self")
                            || range == 0
                                && (spell.targets.contains("none")
                                    || spell.targets.contains("ground")))
                } else if self.exact_spells() {
                    self.spell_accepts(spell, target)
                } else {
                    self.spell_enemy(target) || spell.targets.contains("ground")
                }
            }
            SpellEffect::Heal | SpellEffect::Enchant if self.exact_spells() => {
                self.can_mend(spell, target)
            }
            SpellEffect::Heal | SpellEffect::Enchant => {
                target == self.player && spell.targets.contains("self")
                    || self.can_aid(spell, target)
            }
            SpellEffect::Create
            | SpellEffect::Transform
            | SpellEffect::Teleport
            | SpellEffect::Blink
            | SpellEffect::Redistribute
            | SpellEffect::Summon => self.arcane_target(spell, level, target),
            SpellEffect::Recover(energy) => {
                target == self.player
                    && (energy != SpellEnergy::Bionic || self.bionic_capacity_j() > 0)
                    && (energy != SpellEnergy::Fatigue || self.needs.is_some())
            }
            SpellEffect::Noise => {
                self.senses_enabled() && (spell.targets.contains("ground") || target == self.player)
            }
            SpellEffect::Rite => {
                spell
                    .rite
                    .as_ref()
                    .and_then(crate::Rite::since)
                    .is_some_and(|wave| self.in_wave(wave))
                    && self.spell_accepts(spell, target)
            }
        };
        ensure!(valid, "invalid target for {id}");
        if let Some(req) = spell.rules.as_ref().and_then(|r| r.components.as_ref()) {
            self.plan_requirements(&RecipeCatalog::default(), req, 1, true)?;
        }
        let impact = if spell.projectile && spell.rules.is_some() {
            self.spell_impact(target)
        } else if spell.projectile {
            let mut path = self.projectile_path(target);
            ensure!(!path.is_empty(), "no projectile path");
            // Nothing enters the square behind a closed corner.
            let before = path.iter().rev().nth(1).copied().unwrap_or(self.player);
            if self.vehicle_corner(before, path[path.len() - 1]).is_some() {
                path.pop();
            }
            let end = path.last().copied().unwrap_or(self.player);
            path.into_iter()
                .find(|&p| self.zombies.iter().any(|m| m.position == p))
                .unwrap_or(end)
        } else {
            target
        };
        let survivor = self.spell_survivor().expect("magic survivor");
        let scale = self.spell_scale(spell, survivor);
        let (mut cost, mut moves) =
            if self.weapon().is_some() && spell.flags.contains("MOD_MELEE_MOVES") {
                spell.weapon_costs(level, self.stamina_cost(), self.attack_cost())
            } else {
                (spell.energy_cost(level), spell.casting_time(level))
            };
        let hands = !spell.flags.contains("NO_HANDS");
        if hands {
            let n = (self.hand_encumbrance(Side::Left) + self.hand_encumbrance(Side::Right))
                .saturating_sub(10);
            cost = cost.saturating_add(n.saturating_mul(match spell.source {
                SpellEnergy::Stamina => 100,
                SpellEnergy::Health => 1,
                _ => 10,
            }));
        }
        if !spell.flags.contains("NO_LEGS") {
            let legs = self.clothing_encumbrance(BodyPart::LegL)
                + self.clothing_encumbrance(BodyPart::LegR);
            moves =
                moves.saturating_add(legs.saturating_sub(spell.leg_threshold).saturating_mul(3));
        }
        if spell.flags.contains("SOMATIC") {
            let arms = self.clothing_encumbrance(BodyPart::ArmL)
                + self.clothing_encumbrance(BodyPart::ArmR);
            moves =
                moves.saturating_add(arms.saturating_sub(spell.arm_threshold).saturating_mul(2));
        }
        if hands
            && !spell.flags.contains("PHYSICAL")
            && self
                .weapon()
                .and_then(|w| self.item_definition(w))
                .is_some_and(|w| !w.flags.contains("MAGIC_FOCUS"))
        {
            moves = (f64::from(moves) * 1.5).round() as u32;
        }
        let discount = (1. - scale).max(0.1);
        let moves = self.elapsed_cost(((f64::from(moves) * discount) as u32).max(1));
        let cost = if !pay_energy || spell.source == SpellEnergy::None {
            0
        } else {
            (f64::from(cost) * discount) as u32
        };
        // Pay from the healthiest affordable part, preferring a limb on ties.
        let blood_part = if pay_energy && spell.source == SpellEnergy::Health {
            self.injuries()
                .context("no health pools")?
                .parts()
                .filter(|(_, p)| u32::from(p.hp) > cost)
                .max_by_key(|(_, p)| p.hp)
                .map(|(part, _)| part)
        } else {
            None
        };
        ensure!(
            !pay_energy
                || match spell.source {
                    SpellEnergy::None => true,
                    SpellEnergy::Health => blood_part.is_some(),
                    SpellEnergy::Fatigue => self.needs.as_ref().is_some_and(|n| n.fatigue < 575),
                    SpellEnergy::Pain => false,
                    SpellEnergy::Mana => self.mana() >= cost,
                    SpellEnergy::Stamina => survivor.stamina >= cost,
                    SpellEnergy::Bionic => self.bionic_power_j() >= u64::from(cost) * 1000,
                },
            "insufficient spell energy"
        );
        let powers = spell.power(level);
        let melee_bonus = spell
            .rules
            .as_ref()
            .and_then(|r| {
                let weapon = self.item_definition(self.weapon()?)?;
                let wear = self
                    .weapon_instance()
                    .and_then(|id| self.weapon_condition(id))
                    .map_or(0, |w| w.level);
                let edge = weapon.cutting_at_level(wear);
                if !r.melee_types.is_empty() {
                    if let SpellEffect::Attack(ty) = effect {
                        return self
                            .spell_weapon_damage(spell)
                            .into_iter()
                            .find(|u| u.kind == ty)
                            .map(|u| u.amount);
                    }
                }
                if spell.flags.contains("ADD_MELEE_DAM") {
                    Some(edge.max(weapon.bashing_at_level(wear)))
                } else if r.melee_edge && weapon.edge_type() == crate::DamageType::Cut {
                    Some(edge)
                } else {
                    None
                }
            })
            .unwrap_or(0);
        let scale_power = |p: i32| {
            if matches!(effect, SpellEffect::Attack(_))
                || (effect == SpellEffect::Heal && spell.rules.is_none())
            {
                ((f64::from(p) * (1. + scale).max(0.)).round() as i32)
                    .saturating_add(i32::from(melee_bonus))
            } else {
                p
            }
        };
        Ok(SpellPreview {
            target,
            impact,
            progress: self.spell_progress(id),
            blood_part,
            level,
            range,
            radius: spell.radius(level),
            energy: spell.source,
            cost,
            moves,
            power: (scale_power(powers.0), scale_power(powers.1)),
        })
    }

    /// Stage area attacks in a copy so failed loot placement cannot partially
    /// kill the group, spend mana or advance any of the random streams.
    pub fn cast_spell(&mut self, id: &str, target: Point) -> Result<SpellReport> {
        let mut cast = self.preview_spell(id, target)?;
        if !self.lua_allow_spell_cast(id) {
            anyhow::bail!("spell cast blocked by Lua hook");
        }
        let spell = self.spell(id).expect("learned");
        let mut next = self.clone();
        next.clear_action_feedback();
        next.reset_aim();
        let xp = self.cast_experience(spell);
        let chance = self.failure_chance(spell, cast.level);
        let state = next.magic.as_mut().expect("enabled");
        if spell.rules.is_some() && state.rolls.uniform() < chance {
            let experience = state.award(spell, xp / 5, false);
            next.learn_linked_spells(spell);
            next.advance_clock(Outcome::Waited, 0, cast.moves, next.load());
            *self = next;
            return Ok(SpellReport {
                cast,
                power: 0,
                drawn: Vec::new(),
                hits: Vec::new(),
                healed: 0,
                success: false,
                experience,
                self_damage: 0,
            });
        }
        if spell.flags.contains("RANDOM_TARGET") {
            let candidates = self.seeker_targets(spell, cast.level);
            cast.target = candidates[state.rolls.below(candidates.len() as u64) as usize];
            cast.impact = self.spell_impact(cast.target);
        }
        let (lo, hi) = cast.power;
        let power = if lo == hi {
            lo
        } else {
            (i64::from(lo)
                + state
                    .rolls
                    .below((i64::from(hi) - i64::from(lo) + 1) as u64) as i64) as i32
        };
        let mut result = SpellReport {
            cast,
            power,
            drawn: Vec::new(),
            hits: Vec::new(),
            healed: 0,
            success: true,
            experience: state.award(spell, xp, true),
            self_damage: 0,
        };
        next.learn_linked_spells(spell);
        if let Some(req) = spell.rules.as_ref().and_then(|r| r.components.as_ref()) {
            let spent = next.plan_requirements(&RecipeCatalog::default(), req, 1, true)?;
            next.apply_consumption(&spent);
        }
        if let Some(part) = cast.blood_part {
            next.spend_blood(part, cast.cost as u16)
        } else {
            next.modify_energy(cast.energy, -i64::from(cast.cost));
        }
        let mut staged = chain::Staged::default();
        next.resolve_effect(spell, cast, power, &mut result, &mut staged)?;
        next.advance_clock(Outcome::Waited, 0, cast.moves, next.load());
        if next.in_wave(crate::world::gates::SM_SPELL_BODY) {
            next.cap_monster_credits();
        }
        if next.hp > 0 {
            for (id, cast, power) in staged.creations {
                let effect = next.spell(&id).expect("validated creation");
                next.cast_arcane(effect, cast, power)?;
            }
            for (id, level) in staged.enchantments {
                let effect = next.spell(&id).expect("validated enchantment");
                next.timed_spell(effect, level, None);
            }
            if next.map.catalog().extended_spells() {
                next.observe();
            }
        }
        for (kind, cells) in staged.fields {
            next.place_field_area(kind, cells);
        }
        *self = next;
        self.lua_on_spell_cast(id, cast.target);
        Ok(result)
    }

    /// Whether a `cast_spell` item action requires picking a target square.
    pub fn cast_spell_needs_target(&self, item: u64, slot: usize) -> bool {
        let Some((_, action)) = self.use_action(item, slot) else {
            return false;
        };
        let crate::UseRule::CastSpell(spec) = &action.rule else {
            return false;
        };
        let Some(spell) = self.spell(&spec.spell_id) else {
            return false;
        };
        let level = spec.level.clamp(0, i32::from(spell.level_cap)) as u8;
        !spell.targets.contains("self")
            && !(spell.range(level) == 0
                && (spell.targets.contains("none") || spell.targets.contains("ground")))
    }

    /// Reason a `cast_spell` item action cannot currently be used, if any.
    pub fn cast_spell_item_denial(&self, item: u64, slot: usize) -> Option<crate::UseDenial> {
        use super::injuries::remedies::LIQUID_SLOT;
        use crate::UseDenial;
        if !self.in_wave(super::gates::ITEMS_CAST_SPELL) || self.magic.is_none() {
            return Some(UseDenial::Incompatible);
        }
        let (kind, action) = self.use_action(item, slot)?;
        let crate::UseRule::CastSpell(spec) = &action.rule else {
            return Some(UseDenial::Incompatible);
        };
        let spell = self.spell(&spec.spell_id)?;
        if spell.effect.is_none() {
            return Some(UseDenial::Incompatible);
        }
        if spec.need_worn && !self.worn_armor_ids().any(|id| id == item) {
            return Some(UseDenial::NotWorn);
        }
        if spec.need_wielding && self.weapon_instance() != Some(item) {
            return Some(UseDenial::NotWielded);
        }
        let def = self.item_definition(kind)?;
        if slot >= LIQUID_SLOT {
            if self.contents(item).map_or(true, |c| c.charges == 0) {
                return Some(UseDenial::Empty);
            }
        } else if def.kind == "COMESTIBLE" {
            if self.instance(item).map_or(true, |i| i.count == 0) {
                return Some(UseDenial::Empty);
            }
        } else if def.charges_per_use > 0
            && self
                .power(item)
                .map_or(true, |(_, held)| held < def.charges_per_use)
        {
            return Some(UseDenial::NeedsCharges(def.charges_per_use));
        }
        None
    }

    /// Cast a spell stored on an item (`use_action: "cast_spell"`, BN
    /// `cast_spell_actor::use`, `src/iuse_actor.cpp:2913-2954`, `#502`).
    pub fn cast_spell_from_item(
        &mut self,
        item: u64,
        slot: usize,
        target: Point,
    ) -> Result<SpellReport> {
        use super::injuries::remedies::LIQUID_SLOT;
        ensure!(
            self.in_wave(super::gates::ITEMS_CAST_SPELL),
            "item spell casting disabled"
        );
        let inst = self.instance(item).context("no such item")?;
        ensure!(inst.position.is_none(), "item is not carried");
        let (kind, action) = self.use_action(item, slot).context("no such action")?;
        let crate::UseRule::CastSpell(spec) = action.rule.clone() else {
            anyhow::bail!("item does not cast a spell");
        };
        if let Some(denial) = self.cast_spell_item_denial(item, slot) {
            anyhow::bail!("the item cannot be used now: {denial:?}");
        }
        let def = self.item_definition(kind).context("unknown item")?;
        let holder_def = self.item_definition(inst.kind);
        let pay_energy = def.flags.contains("USE_PLAYER_ENERGY")
            || holder_def.is_some_and(|d| d.flags.contains("USE_PLAYER_ENERGY"));
        let is_comestible = def.kind == "COMESTIBLE";
        let charges_per_use = def.charges_per_use;
        let spell = self.spell(&spec.spell_id).context("unknown spell")?;
        let level = spec.level.clamp(0, i32::from(spell.level_cap)) as u8;
        let mut cast =
            self.preview_spell_inner(&spec.spell_id, level, target, pay_energy, false)?;
        if !self.lua_allow_spell_cast(&spec.spell_id) {
            anyhow::bail!("spell cast blocked by Lua hook");
        }
        let mut next = self.clone();
        next.clear_action_feedback();
        next.reset_aim();
        if slot >= LIQUID_SLOT {
            next.remove_liquid_portions(item, 1);
        } else if is_comestible {
            next.consume_material(item, 1);
        } else if charges_per_use > 0 {
            let (holder, _) = next.power(item).context("missing item charges")?;
            ensure!(
                next.drain(holder, charges_per_use),
                "failed to spend item charges"
            );
        }
        let chance = if spec.no_fail {
            0.0
        } else {
            self.failure_chance(spell, cast.level)
        };
        let state = next.magic.as_mut().expect("enabled");
        if !spec.no_fail && spell.rules.is_some() && state.rolls.uniform() < chance {
            next.advance_clock(Outcome::Waited, 0, cast.moves, next.load());
            *self = next;
            return Ok(SpellReport {
                cast,
                power: 0,
                drawn: Vec::new(),
                hits: Vec::new(),
                healed: 0,
                success: false,
                experience: 0,
                self_damage: 0,
            });
        }
        if spell.flags.contains("RANDOM_TARGET") {
            let candidates = self.seeker_targets(spell, cast.level);
            cast.target = candidates[state.rolls.below(candidates.len() as u64) as usize];
            cast.impact = self.spell_impact(cast.target);
        }
        let (lo, hi) = cast.power;
        let power = if lo == hi {
            lo
        } else {
            (i64::from(lo)
                + state
                    .rolls
                    .below((i64::from(hi) - i64::from(lo) + 1) as u64) as i64) as i32
        };
        let mut result = SpellReport {
            cast,
            power,
            drawn: Vec::new(),
            hits: Vec::new(),
            healed: 0,
            success: true,
            experience: 0,
            self_damage: 0,
        };
        if let Some(req) = spell.rules.as_ref().and_then(|r| r.components.as_ref()) {
            let spent = next.plan_requirements(&RecipeCatalog::default(), req, 1, true)?;
            next.apply_consumption(&spent);
        }
        if pay_energy {
            if let Some(part) = cast.blood_part {
                next.spend_blood(part, cast.cost as u16)
            } else {
                next.modify_energy(cast.energy, -i64::from(cast.cost));
            }
        }
        let mut staged = chain::Staged::default();
        next.resolve_effect(spell, cast, power, &mut result, &mut staged)?;
        next.advance_clock(Outcome::Waited, 0, cast.moves, next.load());
        if next.in_wave(crate::world::gates::SM_SPELL_BODY) {
            next.cap_monster_credits();
        }
        if next.hp > 0 {
            for (id, cast, power) in staged.creations {
                let effect = next.spell(&id).expect("validated creation");
                next.cast_arcane(effect, cast, power)?;
            }
            for (id, level) in staged.enchantments {
                let effect = next.spell(&id).expect("validated enchantment");
                next.timed_spell(effect, level, None);
            }
            if next.map.catalog().extended_spells() {
                next.observe();
            }
        }
        for (kind, cells) in staged.fields {
            next.place_field_area(kind, cells);
        }
        *self = next;
        self.lua_on_spell_cast(&spec.spell_id, cast.target);
        Ok(result)
    }

    fn resolve_effect(
        &mut self,
        spell: &'a Spell,
        cast: SpellPreview,
        power: i32,
        result: &mut SpellReport,
        staged: &mut chain::Staged,
    ) -> Result<()> {
        let effect = spell.effect.expect("supported");
        // Fix the tiles first: a victim that dies would leave free ground.
        let cells = self.exact_spells().then(|| self.spell_cells(spell, cast));
        match effect {
            SpellEffect::Wonder => {
                return self.cast_wonder(spell, cast, power, result, staged);
            }
            SpellEffect::Rite => {
                let fallback = [cast.target];
                let targets = cells.as_deref().unwrap_or(&fallback);
                self.perform_rite(spell, cast, power, targets)?
            }
            SpellEffect::Push | SpellEffect::Dash | SpellEffect::Swap => {
                self.displace(spell, cast, power, result)?
            }
            SpellEffect::Attack(kind) if cells.is_some() => {
                let cells = cells.as_deref().unwrap_or_default();
                self.strike_cells(spell, kind, cast, power, cells, result)?;
                if spell.flags.contains("SWAP_POS") {
                    self.follow_strike(cast.target)?;
                }
            }
            SpellEffect::Heal | SpellEffect::Enchant if cells.is_some() => {
                let cells = cells.as_deref().unwrap_or_default();
                self.mend_cells(spell, cast, power, cells, result, staged)?;
            }
            SpellEffect::Attack(kind) => {
                // Earlier campaigns finish the cast of a dead survivor.
                let ends = self.in_wave(1);
                for slot in self.monster_slots() {
                    if ends && self.hp == 0 {
                        break;
                    }
                    let Some(index) = self.monster_index(slot) else {
                        continue;
                    };
                    let m = &self.zombies[index];
                    let pos = m.position;
                    let hostile = m.attitude(self.player) == MonsterAttitude::Attack;
                    let friend = m.attitude(self.player) == MonsterAttitude::Friend;
                    if !(hostile
                        && (!self.map.catalog().extended_spells()
                            || spell.targets.contains("hostile"))
                        || self.map.catalog().extended_spells()
                            && friend
                            && spell.targets.contains("ally"))
                        || !self.spell_hits(spell, cast, pos)
                    {
                        continue;
                    }
                    let monster = m.kind.id().to_owned();
                    let raw = power.clamp(0, 65535) as u16;
                    let mut unit = DamageUnit {
                        kind,
                        amount: raw,
                        penetration: spell.penetration(cast.level),
                    };
                    let defenses = self.monster_defenses(m);
                    if let Some(d) = &defenses {
                        d.mitigate(&mut unit);
                    }
                    let damage = DamageReport {
                        kind,
                        raw,
                        blocked: raw - unit.amount,
                        dealt: unit.amount.min(m.hp),
                        flared: crate::world::Flared::None,
                    };
                    let mut rows = vec![damage];
                    let mut total = u32::from(unit.amount);
                    for mut extra in self
                        .spell_weapon_damage(spell)
                        .into_iter()
                        .filter(|u| u.kind != kind)
                    {
                        let raw = extra.amount;
                        if let Some(d) = &defenses {
                            d.mitigate(&mut extra);
                        }
                        let remaining = u32::from(m.hp).saturating_sub(total) as u16;
                        let dealt = extra.amount.min(remaining);
                        total = total.saturating_add(u32::from(extra.amount));
                        rows.push(DamageReport {
                            kind: extra.kind,
                            raw,
                            blocked: raw - extra.amount,
                            dealt,
                            flared: crate::world::Flared::None,
                        });
                    }
                    let outcome = self.land_blow(index, super::mood::Culprit::Character, |world| {
                        world.damage_monster_rows(index, total, &rows)
                    });
                    ensure!(
                        outcome != Outcome::Blocked,
                        "cannot place spell victim loot"
                    );
                    let killed = outcome == Outcome::Killed;
                    result.hits.push(SpellHit {
                        position: pos,
                        monster,
                        damage,
                        additional_damage: rows.into_iter().skip(1).collect(),
                        killed,
                    });
                    if !killed {
                        self.timed_spell(spell, cast.level, Some(index));
                    }
                }
                if spell.rules.is_some()
                    && !(ends && self.hp == 0)
                    && spell.targets.contains("self")
                    && self.spell_hits(spell, cast, self.player)
                {
                    let unit = DamageUnit {
                        kind,
                        amount: power.clamp(0, 65535) as u16,
                        penetration: spell.penetration(cast.level),
                    };
                    self.spell_harm_caster(spell, unit);
                    result.self_damage = self.damage_taken;
                }
                if spell.flags.contains("SWAP_POS") {
                    self.follow_strike(cast.target)?;
                }
            }
            SpellEffect::Heal | SpellEffect::Enchant if cast.target != self.player => {
                if self.can_aid(spell, cast.target) {
                    result.healed = result
                        .healed
                        .saturating_add(self.aid_companion(spell, cast, power)?);
                }
            }
            SpellEffect::Create if self.map.catalog().extended_spells() => {
                staged.creations.push((spell.id.clone(), cast, power));
            }
            SpellEffect::Create
            | SpellEffect::Transform
            | SpellEffect::Teleport
            | SpellEffect::Blink
            | SpellEffect::Redistribute
            | SpellEffect::Summon => self.cast_arcane(spell, cast, power)?,
            SpellEffect::Enchant if self.map.catalog().extended_spells() => {
                staged.enchantments.push((spell.id.clone(), cast.level));
            }
            SpellEffect::Enchant => self.timed_spell(spell, cast.level, None),
            SpellEffect::Heal => {
                result.healed = result.healed.saturating_add(
                    self.heal_spell(power.unsigned_abs().min(u32::from(u16::MAX)) as u16),
                )
            }
            SpellEffect::Recover(source) => self.modify_energy(source, i64::from(power)),
            SpellEffect::Noise => {
                self.noise(cast.impact, power.clamp(1, 255) as u8, self.elapsed_moves)
            }
        }
        if spell.flags.contains("LOUD") {
            self.noise(self.player, 90, self.elapsed_moves);
        }
        if let Some(field) = self.spell_field(spell, cast, cells.as_deref()) {
            staged.fields.push(field);
        }
        self.cast_followups(spell, cast, result, staged)
    }

    fn spell_harm_caster(&mut self, spell: &Spell, mut unit: DamageUnit) {
        if !self.equipment_blocks_enabled() {
            // Legacy casts always hit the torso and spend no location rolls.
            self.protect(BodyPart::Torso, &mut unit, None, 100);
            self.implant_protect(BodyPart::Torso, &mut unit, 100);
            unit.mitigate(u32::from(self.mutation_armor(unit.kind)));
            let amount = self.shield_absorb(unit.kind, unit.amount);
            self.receive_units(BodyPart::Torso, [(unit.kind, amount)], false);
        } else if unit.amount > 0 {
            self.spell_hit_player(spell, crate::AttackSource::Projectile, unit);
        }
    }

    fn modify_energy(&mut self, energy: SpellEnergy, delta: i64) {
        let change =
            |n: u32, max: u32| i64::from(n).saturating_add(delta).clamp(0, i64::from(max)) as u32;
        match energy {
            SpellEnergy::None => {}
            SpellEnergy::Health => unreachable!("paid from selected part"),
            SpellEnergy::Pain => self.spell_pain(delta),
            SpellEnergy::Fatigue => {
                let n = self.needs.as_mut().expect("checked fatigue");
                n.fatigue = (i64::from(n.fatigue) - delta).clamp(0, i64::from(i32::MAX)) as i32;
            }
            SpellEnergy::Mana => {
                let maximum = self.max_mana();
                let s = self.magic.as_mut().expect("enabled");
                s.mana = change(s.mana.min(maximum), maximum);
                if s.mana == maximum {
                    s.remainder = 0;
                }
            }
            SpellEnergy::Stamina => {
                let max = self.stamina_max();
                let s = self.survivor.as_mut().expect("survivor");
                s.stamina = change(s.stamina, max);
                if self.running && !s.can_run(max) {
                    self.running = false;
                    self.stopped_running = true;
                }
            }
            SpellEnergy::Bionic => self.change_implant_power(delta.saturating_mul(1000)),
        }
    }
    pub(super) fn restore_magic(
        &mut self,
        saved: Option<&Magic>,
        community: Option<&super::community::State>,
        saved_bionics: Option<&super::bionics::Bionics>,
    ) -> Result<()> {
        let Some(s) = saved else {
            ensure!(self.magic.is_none(), "missing spell rules");
            return Ok(());
        };
        let initial = self.magic.as_ref().context("unexpected spell book")?;
        let data = self.map.catalog();
        let mut known = initial.known.clone();
        ensure!(
            self.spell_progression() || s.studied.len() as u64 <= self.elapsed_moves / 60_000,
            "insufficient spell study time"
        );
        for (spell, book) in &s.studied {
            ensure!(
                data.spell(spell).is_some_and(Spell::supported)
                    && data
                        .item_definition(book)
                        .is_some_and(|def| def.teaches_spells.contains(spell))
                    && known.insert(spell.clone(), 0).is_none(),
                "invalid learned spell"
            );
        }
        ensure!(
            s.intelligence == initial.intelligence && s.rules == initial.rules,
            "changed spell book"
        );
        if let Some(state) = community {
            state.validate_spellbooks(s.progression.as_ref().map(|p| &p.study_moves))?;
            state.restore_taught_spells(
                data,
                &mut known,
                s.progression.as_ref().map(|p| &p.xp),
                self.elapsed_moves,
            )?;
        }
        if self.in_wave(super::gates::BIONIC_LEARNED_SPELLS) {
            if let Some(bionics) = saved_bionics {
                for id in bionics.installed_ids() {
                    for (spell_id, level) in data.bionic_learned_spells(id) {
                        if !s.known.contains_key(spell_id) {
                            continue;
                        }
                        if let Some(spell) = data.spell(spell_id) {
                            let capped = (*level).min(spell.level_cap);
                            known
                                .entry(spell_id.clone())
                                .and_modify(|v| *v = (*v).max(capped))
                                .or_insert(capped);
                        }
                    }
                }
            }
        }
        if self.in_wave(super::gates::SPELL_LEARN_SPELLS) {
            loop {
                let mut added = false;
                let unlocked: Vec<String> = known
                    .keys()
                    .filter_map(|parent| {
                        let req_level = s.known.get(parent).copied()?;
                        let entries = data.spell(parent)?.row()["learn_spells"].as_object()?;
                        Some(
                            entries
                                .iter()
                                .filter_map(|(id, req)| {
                                    let req = u8::try_from(req.as_u64()?).ok()?;
                                    (req_level >= req
                                        && s.known.contains_key(id)
                                        && data.spell(id).is_some())
                                    .then(|| id.clone())
                                })
                                .collect::<Vec<_>>(),
                        )
                    })
                    .flatten()
                    .collect();
                for id in unlocked {
                    if let std::collections::btree_map::Entry::Vacant(e) = known.entry(id) {
                        e.insert(0);
                        added = true;
                    }
                }
                if !added {
                    break;
                }
            }
        }
        self.validate_progress(s, &known, community.and_then(|c| c.taught_experience()))?;
        ensure!(
            self.elapsed_moves != 0 || (s.mana == self.mana() && s.remainder == initial.remainder),
            "invalid mana reserve"
        );
        self.magic = Some(s.clone());
        self.validate_spell_effects(self.spell_effects(), true)?;
        Ok(())
    }

    /// The initial character's reserve need not be the trained player's
    /// ceiling. Validate after equipment, mutations and the Lua party load.
    pub(super) fn validate_mana(&self) -> Result<()> {
        let Some(s) = &self.magic else {
            return Ok(());
        };
        let maximum = self.max_mana();
        let (_, period) = self.mana_rate(maximum);
        ensure!(
            s.mana <= maximum && s.remainder < period && (s.mana < maximum || s.remainder == 0),
            "invalid mana reserve"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Catalog, MapSpec, Survivor, Wave};
    use serde_json::json;

    /// Checks `MAGIC_MANA_BONUSES` (#215): mutation `mana_modifier`, `mana_multiplier`,
    /// and `mana_regen_multiplier` plus carried/wielded `MANA_CAP` and `MANA_REGEN`
    /// enchantments apply outside Lua RPG mode, clamp mana when lost, clear
    /// `unsupported_relic_values`, and leave pre-wave `0.229.0` saves unchanged.
    #[test]
    fn mutation_and_relic_mana_bonuses_apply_only_in_wave() {
        let records = json!([
            {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2},
            {"type":"mutation","id":"CLASS_MAGE","name":{"str":"Mage"},"points":0,
             "mana_modifier":500,"mana_multiplier":1.5,"mana_regen_multiplier":2.0},
            {"type":"GENERIC","id":"mana_staff","name":{"str":"mana staff"},
             "relic_data":{"passive_effects":[{"conditions":["WIELD"],"values":[
                 {"value":"MANA_CAP","add":100,"multiply":0.25},
                 {"value":"MANA_REGEN","multiply":1.0}]}]}},
            {"type":"GENERIC","id":"scaled_mana_charm","name":{"str":"scaled charm"},
             "relic_data":{"passive_effects":[{"values":[
                 {"value":"MANA_CAP","add":{"u_val":"spell_level"}}]}]}}
        ]);
        let data = Catalog::from_json(&records.to_string()).unwrap();

        let make = |wave: Wave| {
            let map: MapSpec =
                serde_json::from_value(json!({"rows":["..."],"fill_ter":"floor"})).unwrap();
            let mut w = World::new(map.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
            w.enable_wave(wave).unwrap();
            w.set_survivor(Survivor::new(&data)).unwrap();
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w.enable_mutations(&["CLASS_MAGE"]).unwrap();
            w.enable_magic(8, &[]).unwrap();
            let staff = w
                .give_starting_item(data.item_kind("mana_staff").unwrap())
                .unwrap();
            (w, staff)
        };

        // Pre-wave 0.229.0 keeps legacy behavior (ignores mutation perks and MANA_CAP/MANA_REGEN).
        let (mut old, old_staff) = make(Wave::of_release("0.229.0").unwrap());
        assert_eq!(old.max_mana(), 1000);
        old.apply(crate::Action::Wield(old_staff));
        assert_eq!(old.max_mana(), 1000);
        assert!(old
            .unsupported_relic_values(old_staff)
            .contains(&"MANA_CAP"));
        assert!(old
            .unsupported_relic_values(old_staff)
            .contains(&"MANA_REGEN"));

        // Current wave applies base(1000) * 1.5 + 500 = 2000 from mutation.
        let (mut w, staff) = make(Wave::CURRENT);
        // Scaled MANA_CAP entries never populate `passive.mana`, so they stay unsupported.
        let scaled = w
            .give_starting_item(data.item_kind("scaled_mana_charm").unwrap())
            .unwrap();
        assert!(w.unsupported_relic_values(scaled).contains(&"MANA_CAP"));
        assert_eq!(w.max_mana(), 2000);
        assert_eq!(w.mana(), 2000);
        assert!(w.unsupported_relic_values(staff).is_empty());

        // Wielding the staff adds trunc(100 + 2000 * 0.25) = 600 -> 2600 max mana.
        w.apply(crate::Action::Wield(staff));
        assert_eq!(w.max_mana(), 2600);
        let (rate, period) = w.mana_rate(2600);
        // Base regen (2600 / (8*3600)) * 2.0 (mutation) * (1 + 1.0) (relic) = 4x base rate.
        let (base_rate, base_period) = data.mana_rate(2600);
        assert_eq!(period, base_period * 1000);
        assert_eq!(rate, u64::from(base_rate) * 4 * 1000);

        // Drain to 2400 then verify dropping the staff clamps mana down to 2000.
        w.modify_energy(SpellEnergy::Mana, 400);
        assert_eq!(w.mana(), 2400);
        w.apply(crate::Action::Drop {
            id: staff,
            count: 1,
            position: Point { x: 0, y: 0 },
        });
        assert_eq!(w.max_mana(), 2000);
        assert_eq!(w.mana(), 2000);
    }

    /// Checks: installing a bionic with `learned_spells` teaches the spell at
    /// the declared level (clamped to `level_cap`), uninstalling forgets it
    /// unless another installed bionic also grants it, and pre-gate `0.233.0`
    /// leaves spells unchanged. Why: `#282` (`MagicalNights` `bio_sneeze_beam`).
    /// How: load two bionics sharing `bionic_zap` (level 4 and 2) and verify
    /// `learn_bionic_spells` / `forget_bionic_spells` behavior.
    #[test]
    fn bionic_learned_spells_teach_on_install_and_forget_on_remove() -> Result<()> {
        let data = crate::Catalog::from_json(
            &serde_json::json!([
                {"type":"terrain","id":"t_dirt","name":"soil","move_cost":2,"symbol":".","flags":["TRANSPARENT"]},
                {"type":"SPELL","id":"bionic_zap","name":"Zap","description":"x","effect":"attack","valid_targets":["hostile"],"max_level":6,"min_damage":1,"max_damage":5,"base_energy_cost":10,"final_energy_cost":10,"base_casting_time":100,"final_casting_time":100},
                {"type":"bionic","id":"bio_zap_a","name":"zap a","description":"x","capacity":"1 kJ","learned_spells":[["bionic_zap",4]]},
                {"type":"bionic","id":"bio_zap_b","name":"zap b","description":"x","capacity":"1 kJ","learned_spells":[["bionic_zap",2]]}
            ])
            .to_string(),
        )?;
        let make = |wave, installed: &[&str]| -> Result<World<'_>> {
            let spec: crate::MapSpec =
                serde_json::from_value(serde_json::json!({"rows":["..."],"fill_ter":"t_dirt"}))
                    .unwrap();
            let mut w = World::new(spec.build(&data)?, Point { x: 0, y: 0 })?;
            w.enable_wave(wave)?;
            w.set_survivor(crate::Survivor::new(&data))?;
            w.enable_injuries()?;
            w.enable_combat()?;
            w.enable_bionics(installed, 0)?;
            w.enable_magic(8, &[])?;
            Ok(w)
        };
        let mut w = make(crate::Wave::CURRENT, &["bio_zap_a", "bio_zap_b"])?;
        w.learn_bionic_spells("bio_zap_a");
        assert_eq!(w.learned_spell_level("bionic_zap"), Some(4));
        // Still supplied by bio_zap_b, so forgetting bio_zap_a keeps it.
        w.forget_bionic_spells("bio_zap_a");
        assert_eq!(w.learned_spell_level("bionic_zap"), Some(4));

        let mut single = make(crate::Wave::CURRENT, &[])?;
        single.learn_bionic_spells("bio_zap_a");
        assert_eq!(single.learned_spell_level("bionic_zap"), Some(4));
        single
            .bionics
            .as_mut()
            .unwrap()
            .insert_installed_for_test("bio_zap_a");
        single.advance_time(100).unwrap();
        let snap = single.snapshot()?;
        let mut reloaded = make(crate::Wave::CURRENT, &[])?;
        reloaded.restore_snapshot(&snap, |_| unreachable!())?;
        assert_eq!(reloaded.learned_spell_level("bionic_zap"), Some(4));
        reloaded
            .bionics
            .as_mut()
            .unwrap()
            .remove_installed_for_test("bio_zap_a");
        reloaded.forget_bionic_spells("bio_zap_a");
        assert_eq!(reloaded.learned_spell_level("bionic_zap"), None);
        let removed_snap = reloaded.snapshot()?;
        let mut reloaded_after_remove = make(crate::Wave::CURRENT, &[])?;
        reloaded_after_remove.restore_snapshot(&removed_snap, |_| unreachable!())?;
        assert_eq!(
            reloaded_after_remove.learned_spell_level("bionic_zap"),
            None
        );

        let mut old = make(crate::Wave::of_release("0.233.0").unwrap(), &[])?;
        old.learn_bionic_spells("bio_zap_a");
        assert_eq!(old.learned_spell_level("bionic_zap"), None);
        Ok(())
    }

    /// Checks `#502`: item `use_action: "cast_spell"` lists bottled liquids and
    /// wielded tools, casts unlearned spells with `no_fail`, spends liquid
    /// portions / `charges_per_use`, enforces `need_wielding`, and stays disabled
    /// on pre-gate `0.253.0`.
    #[test]
    fn cast_spell_item_use_action_works_and_respects_wave() -> Result<()> {
        let data = Catalog::from_json(
            &serde_json::json!([
                {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
                {"type":"SPELL","id":"potion_mana","name":"Mana Boost","description":"x",
                 "valid_targets":["self"],"flags":["NO_HANDS","NO_LEGS"],
                 "min_damage":750,"max_damage":750,"effect":"recover_energy","effect_str":"MANA"},
                {"type":"CONTAINER","id":"flask","name":"flask","weight":"100 g","volume":"250 ml",
                 "contains":"1 L","seals":true,"watertight":true},
                {"type":"COMESTIBLE","id":"mana_pot","name":{"str":"mana potion"},"weight":"150 g",
                 "volume":"250 ml","phase":"liquid","container":"flask","charges":2,
                 "use_action":{"type":"cast_spell","spell_id":"potion_mana","no_fail":true,"level":0}},
                {"type":"TOOL","id":"mana_wand","name":{"str":"mana wand"},"weight":"200 g",
                 "volume":"250 ml","initial_charges":10,"max_charges":10,"charges_per_use":5,
                 "use_action":{"type":"cast_spell","spell_id":"potion_mana","no_fail":true,"need_wielding":true,"level":0}}
            ])
            .to_string(),
        )?;
        let floor = crate::Cell {
            terrain: data.terrain("t_floor").unwrap(),
            furniture: None,
        };
        let build = |wave| -> Result<_> {
            let mut w = World::new(
                crate::Map::from_cells(&data, 3, 3, vec![floor; 9]),
                Point { x: 1, y: 1 },
            )?;
            w.enable_wave(wave)?;
            w.set_survivor(Survivor::new(&data))?;
            w.enable_injuries()?;
            w.enable_combat()?;
            w.enable_magic(8, &[])?;
            Ok(w)
        };

        let mut w = build(crate::Wave::CURRENT)?;
        let flask = w.give_starting_item(data.item_kind("flask").unwrap())?;
        w.add_liquid(flask, data.item_kind("mana_pot").unwrap(), 2)?;
        let wand = w.give_starting_item(data.item_kind("mana_wand").unwrap())?;
        assert_eq!(w.power(wand), Some((wand, 10)));

        // Spend mana first so mana_pot recovery is observable.
        w.modify_energy(SpellEnergy::Mana, -800);
        let before = w.mana();
        let liquid_use = w
            .item_uses()
            .into_iter()
            .find(|u| u.item == flask && u.action.action == "cast_spell")
            .expect("bottled cast_spell listed");
        assert!(liquid_use.denial.is_none());
        let report = w.cast_spell_from_item(flask, liquid_use.slot, w.player())?;
        assert!(report.success);
        assert_eq!(report.experience, 0);
        assert_eq!(w.mana(), before + 750);
        assert_eq!(w.contents(flask).unwrap().charges, 1);

        // Wand requires wielding and spends 5 charges per cast.
        let wand_use = w
            .item_uses()
            .into_iter()
            .find(|u| u.item == wand && u.action.action == "cast_spell")
            .expect("wand cast_spell listed");
        assert_eq!(wand_use.denial, Some(crate::UseDenial::NotWielded));
        assert!(w
            .cast_spell_from_item(wand, wand_use.slot, w.player())
            .is_err());
        w.apply(crate::Action::Wield(wand));
        let _ = w.cast_spell_from_item(wand, wand_use.slot, w.player())?;
        assert_eq!(w.power(wand).unwrap().1, 5);

        // Pre-gate 0.253.0 keeps cast_spell disabled.
        let mut old = build(crate::Wave::of_release("0.253.0").unwrap())?;
        let owand = old.give_starting_item(data.item_kind("mana_wand").unwrap())?;
        assert!(old
            .item_uses()
            .into_iter()
            .all(|u| u.action.action != "cast_spell"));
        assert!(old.cast_spell_from_item(owand, 0, old.player()).is_err());
        Ok(())
    }
}
