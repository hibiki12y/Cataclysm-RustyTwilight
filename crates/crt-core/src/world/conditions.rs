//! Timed combat states of monsters (blind, deaf, paralysing poison, slime,
//! corrosion) and what holds a tied monster, and the few questions that only
//! these states answer for the survivor: hearing, blindness, immunity and nets.
//!
//! The states of the survivor are doses of the store in `ailments`. A monster
//! keeps its own in one slot of `actor_state`. BN counts whole turns and lets
//! a state act in the turn in which its time runs out, except for deafness.
//! Here a state covers every moment after `from` up to its last move.

use super::{
    actor_state::Slot, death::KillCredit, gates, CombatCondition, Dose, DoseOutcome, Monster,
    World, MOVES_PER_TURN,
};
use crate::{
    fingerprint::Fingerprint, Catalog, DamageType, Map, ModifierRule, MonsterAttitude,
    MonsterDefinition, Point, SpecialAttack,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const SECOND: u64 = MOVES_PER_TURN as u64;
/// The time after which BN's deafness leaves no hearing at all.
const DEAF_SECONDS: u32 = 1800;

/// A timed state of a monster. A bond has no clock and is kept apart.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MonsterCondition {
    Blind,
    Deaf,
    Paralyzed,
    Slimed,
    Corroding,
    Poisoned,
    BadlyPoisoned,
    Zapped,
    Emp,
}

impl MonsterCondition {
    pub const ALL: [Self; 9] = [
        Self::Blind,
        Self::Deaf,
        Self::Paralyzed,
        Self::Slimed,
        Self::Corroding,
        Self::Poisoned,
        Self::BadlyPoisoned,
        Self::Zapped,
        Self::Emp,
    ];

    /// The BN effect id.
    pub fn effect(self) -> &'static str {
        match self {
            Self::Blind => "blind",
            Self::Deaf => "deaf",
            Self::Paralyzed => "paralyzepoison",
            Self::Slimed => "slimed",
            Self::Corroding => "corroding",
            Self::Poisoned => "poison",
            Self::BadlyPoisoned => "badpoison",
            Self::Zapped => "zapped",
            Self::Emp => "emp",
        }
    }

    /// BN asks `has_effect` for deafness after the decay. The others act from
    /// a cache that is one turn longer.
    fn lingers(self) -> bool {
        self != Self::Deaf
    }

    /// Whether the contact attack rules added the state.
    fn venom(self) -> bool {
        matches!(self, Self::Poisoned | Self::BadlyPoisoned)
    }
}

/// What holds a tied monster. It decides how hard the monster must pull.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Binding {
    Loose,
    Net,
    Bolas,
}

/// One state of a monster, for a front end.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct ConditionView {
    pub kind: MonsterCondition,
    pub level: u16,
    pub remaining_moves: u64,
}

/// How deaf the survivor is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Deafness {
    pub level: u16,
    pub seconds: u32,
}

impl Deafness {
    /// BN hears nothing from level 3 on.
    pub fn total(self) -> bool {
        self.level > 2
    }

    /// The share of the loudness that still reaches the ears.
    pub fn factor(self) -> f32 {
        DEAF_SECONDS.saturating_sub(self.seconds) as f32 / DEAF_SECONDS as f32
    }
}

/// `until - from` is a whole number of seconds. `level` is the level at `from`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    from: u64,
    until: u64,
    level: u16,
}

impl Row {
    /// The last move that the state covers.
    fn last(&self, kind: MonsterCondition) -> u64 {
        self.until + u64::from(kind.lingers()) * SECOND
    }

    /// Whether an action or a look at `now` meets the state.
    fn active(&self, kind: MonsterCondition, now: u64) -> bool {
        self.from <= now && now <= self.last(kind)
    }

    /// The level that an action at `now` meets, as BN's counter has it.
    fn level(&self, rule: &ModifierRule, epoch: u64, kind: MonsterCondition, now: u64) -> u16 {
        let seconds = ((self.until - self.from) / SECOND) as u32;
        let age = now.saturating_sub(1).saturating_sub(self.from) / SECOND;
        let age = age.min(u64::from(seconds));
        super::ailments::Span::new(kind.effect(), "num_bp", 0, (seconds, self.level)).level(
            rule,
            epoch + self.from / SECOND,
            age,
        )
    }
}

/// The state of the monster slot.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Conditions {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    rows: BTreeMap<MonsterCondition, Row>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    tied: Option<Binding>,
    /// Item id (e.g. `"net"`, `"bolas"`) returned when the monster breaks free
    /// or dies. Omitted while unset.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    tied_item: Option<String>,
    /// A special of the tied monster left a move debt that is not paid yet.
    /// The slot stays until it is, also when the monster gets free before.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    owes: bool,
    /// The hash of the effect rules, so that a save keeps its numbers.
    rules: u64,
}

/// Earlier saves never recorded later conditions (`Zapped`, `Emp`). Only a
/// monster that currently carries one extends the existing condition fingerprint.
fn rules_hash(data: &Catalog, zapped: bool, emp: bool) -> Result<u64> {
    let mut hash = Fingerprint::new();
    for kind in MonsterCondition::ALL {
        if (kind == MonsterCondition::Zapped && !zapped) || (kind == MonsterCondition::Emp && !emp)
        {
            continue;
        }
        let rule = data.effect_rule(kind.effect());
        // A catalog without poisons has no monster that they could be on.
        if kind.venom() && rule.is_none() {
            continue;
        }
        let rule = rule.context("missing effect of a monster state")?;
        hash.record(&(rule, rule.fight()))?;
    }
    Ok(hash.finish())
}

/// The states of a monster that a BN save brings, which start at its turn.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ImportedConditions {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    rows: BTreeMap<MonsterCondition, (u32, u16)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tied: Option<Binding>,
}

impl ImportedConditions {
    /// Take one effect row of a BN monster. False leaves it to the caller.
    pub(super) fn read(
        &mut self,
        data: &Catalog,
        id: &str,
        (bp, seconds, level): (&str, u32, u16),
    ) -> Result<bool> {
        let Some(kind) = MonsterCondition::ALL.into_iter().find(|k| {
            k.effect() == id
                && !matches!(
                    k,
                    MonsterCondition::Blind | MonsterCondition::Zapped | MonsterCondition::Emp
                )
                && !k.venom()
        }) else {
            return Ok(false);
        };
        ensure!(
            bp == "num_bp" && self.rows.insert(kind, (seconds, level)).is_none(),
            "invalid BN monster effect"
        );
        check(data, kind, seconds, level)?;
        Ok(true)
    }

    /// The rope, net or bolas around a wild monster.
    pub(super) fn bind(&mut self, item: Option<&str>) -> Result<()> {
        ensure!(self.tied.is_none(), "invalid BN monster effect");
        self.tied = Some(match item {
            Some("net") => Binding::Net,
            Some("bolas") => Binding::Bolas,
            _ => Binding::Loose,
        });
        Ok(())
    }

    pub(super) fn is_empty(&self) -> bool {
        self.rows.is_empty() && self.tied.is_none()
    }

    pub(super) fn apply(&self, actor: &mut Monster<'_>, data: &Catalog) -> Result<()> {
        let mut rows = BTreeMap::new();
        for (&kind, &(seconds, level)) in &self.rows {
            ensure!(
                !matches!(
                    kind,
                    MonsterCondition::Blind | MonsterCondition::Zapped | MonsterCondition::Emp
                ),
                "invalid monster condition"
            );
            check(data, kind, seconds, level)?;
            let until = u64::from(seconds) * SECOND;
            rows.insert(
                kind,
                Row {
                    from: 0,
                    until,
                    level,
                },
            );
        }
        ensure!(!self.is_empty(), "invalid monster condition");
        actor.timers.state.conditions = Some(Box::new(Conditions {
            rows,
            tied: self.tied,
            tied_item: None,
            owes: false,
            rules: rules_hash(data, false, false)?,
        }));
        Ok(())
    }
}

/// The limits of the loaded effect.
fn check(data: &Catalog, kind: MonsterCondition, seconds: u32, level: u16) -> Result<()> {
    let rule = data
        .effect_rule(kind.effect())
        .context("missing effect of a monster state")?;
    ensure!(
        (rule.max_duration == 0 || seconds <= rule.max_duration)
            && seconds <= i32::MAX as u32
            && (1..=rule.max_intensity).contains(&level),
        "invalid monster condition"
    );
    Ok(())
}

impl Slot for Conditions {
    fn wave(&self) -> u16 {
        gates::COMBAT_CONDITIONS
    }

    fn validate(&self, world: &World<'_>, _: &Map<'_>, _: &Monster<'_>, _: u64) -> Result<()> {
        let data = world.map.catalog();
        ensure!(
            (self.tied.is_some() || self.owes || !self.rows.is_empty())
                && self.rules
                    == rules_hash(
                        data,
                        self.rows.contains_key(&MonsterCondition::Zapped),
                        self.rows.contains_key(&MonsterCondition::Emp),
                    )?
                && self.tied_item.as_ref().map_or(true, |id| {
                    world.in_wave(gates::COMBAT_DISABLING_AMMO)
                        && self.tied.is_some()
                        && data.item_kind(id).is_some()
                }),
            "invalid monster condition"
        );
        // These deadlines run on the campaign clock, also on a parked map.
        for (&kind, row) in &self.rows {
            ensure!(
                row.from <= world.elapsed_moves
                    && row.from <= row.until
                    && (row.until - row.from) % SECOND == 0,
                "invalid monster condition"
            );
            let seconds = u32::try_from((row.until - row.from) / SECOND)
                .ok()
                .context("invalid monster condition")?;
            check(data, kind, seconds, row.level)?;
            ensure!(
                !kind.venom() || world.in_wave(gates::COMBAT_CONTACT_ATTACKS),
                "invalid monster condition"
            );
            ensure!(
                kind != MonsterCondition::Emp || world.in_wave(gates::COMBAT_EMP_ELECTRIC_FIELD),
                "invalid monster condition"
            );
        }
        Ok(())
    }

    fn survives(&self, _: &MonsterDefinition) -> bool {
        true
    }

    fn travels(&self) -> bool {
        true
    }

    fn postpone(&mut self, caught: u64, by: u64) {
        for (&kind, row) in &mut self.rows {
            if row.last(kind) >= caught {
                row.from = row.from.saturating_add(by);
                row.until = row.until.saturating_add(by);
            }
        }
    }

    fn settled(&self, now: u64) -> bool {
        self.tied.is_none() && !self.owes && self.rows.iter().all(|(&kind, r)| now > r.last(kind))
    }
}

/// Numerator over 901 of BN's `rng( 0, 900 ) <= dice * sides * 1.5 * factor`.
fn release_chance(force: u32, binding: Binding) -> u64 {
    // Twice the factor, so that everything stays whole.
    let twice = match binding {
        Binding::Net => 1,
        Binding::Loose => 2,
        Binding::Bolas => 4,
    };
    (u64::from(force) * 3 * twice / 4 + 1).min(901)
}

/// BN frees these at once.
fn slips_bonds(def: &MonsterDefinition) -> bool {
    ["FISH", "MOLLUSK", "ROBOT"]
        .iter()
        .any(|species| def.species.contains(*species))
        || matches!(def.bodytype.as_str(), "snake" | "blob")
}

impl Monster<'_> {
    fn condition_state(&self) -> Option<&Conditions> {
        self.timers.state.conditions.as_deref()
    }

    /// What holds the monster, if it is tied.
    pub fn bound(&self) -> Option<Binding> {
        self.condition_state()?.tied
    }

    /// Whether a move debt may come from the special of a tied monster.
    pub(in crate::world) fn owes_for_special(&self) -> bool {
        self.condition_state().is_some_and(|c| c.owes)
    }

    /// Stunned, knocked down or tied.
    pub(in crate::world) fn cannot_act(&self, now: u64) -> bool {
        self.disabled_until() > now || self.bound().is_some()
    }

    pub(in crate::world) fn has_state(&self, kind: MonsterCondition, now: u64) -> bool {
        self.condition_state()
            .and_then(|c| c.rows.get(&kind))
            .is_some_and(|r| r.active(kind, now))
    }

    /// BN's blind monster sees only its neighbors.
    pub(in crate::world) fn sightless(&self, now: u64) -> bool {
        self.has_state(MonsterCondition::Blind, now)
    }

    /// Any level of deafness stops a monster from hearing.
    pub(in crate::world) fn deafened(&self, now: u64) -> bool {
        self.has_state(MonsterCondition::Deaf, now)
    }
}

/// The speed, hit and dodge of all states, each truncated on its own as in BN.
#[derive(Clone, Copy, Default)]
struct Sums {
    speed: i32,
    hit: i32,
    dodge: i32,
}

impl World<'_> {
    fn condition_sums(
        &self,
        m: &Monster<'_>,
        applies: impl Fn(Row, MonsterCondition) -> Option<u64>,
    ) -> Sums {
        let mut sums = Sums::default();
        let Some(state) = m.condition_state() else {
            return sums;
        };
        let epoch = self.effect_epoch();
        for (&kind, &row) in &state.rows {
            let Some(now) = applies(row, kind) else {
                continue;
            };
            let Some(rule) = self.map.catalog().effect_rule(kind.effect()) else {
                continue;
            };
            let level = row.level(rule, epoch, kind, now);
            let [hit, dodge] = rule.fight_values(level);
            sums.speed += rule.values(level, false)[4];
            sums.hit += hit;
            sums.dodge += dodge;
        }
        sums
    }

    fn sums_at(&self, m: &Monster<'_>, now: u64) -> Sums {
        self.condition_sums(m, |row, kind| row.active(kind, now).then_some(now))
    }

    /// The hit bonus of an ordinary attack at `now`.
    pub(super) fn condition_hit(&self, m: &Monster<'_>, now: u64) -> f32 {
        self.sums_at(m, now).hit as f32
    }

    /// BN's `get_dodge` without the fall: skill, states, then half when tied.
    pub(super) fn monster_dodge(&self, m: &Monster<'_>, base: u16, now: u64) -> f32 {
        if m.down_until() > now && self.in_wave(gates::COMBAT_CONDITIONS) {
            return 0.;
        }
        let dodge = m.trained_dodge(base) + self.sums_at(m, now).dodge as f32;
        if m.bound().is_some() {
            dodge / 2.
        } else {
            dodge
        }
    }

    /// The dodge roll against a blow at `now`.
    pub(super) fn dodge_roll_of(
        &self,
        m: &Monster<'_>,
        stats: Option<&crate::MonsterCombat>,
        now: u64,
    ) -> i32 {
        if m.disabled_until() > now {
            0
        } else {
            stats.map_or(0, |s| (5. * self.monster_dodge(m, s.dodge, now)) as i32)
        }
    }

    /// The speed for the moves that follow the move `from`.
    pub(super) fn monster_speed(&self, m: &Monster<'_>, from: u64) -> u16 {
        let data = self.map.catalog();
        let plain = m.active_speed(data, from);
        if !self.in_wave(gates::COMBAT_CONDITIONS) {
            return plain;
        }
        let spell = m.spell_speed(data);
        let sap = if m.sap_until() > from { -25 } else { 0 };
        let states = self
            .condition_sums(m, |row, kind| {
                (row.from <= from && from < row.last(kind)).then_some(from + 1)
            })
            .speed;
        if spell == 0 || sap == 0 && states == 0 {
            return plain;
        }
        // BN never slows a creature below a quarter of its own speed.
        let floor = (i32::from(m.stats.speed) + 2) / 4;
        let speed = (i32::from(spell) + sap + states).max(floor);
        m.web_speed(speed.clamp(0, i32::from(u16::MAX)) as u16)
    }

    /// The speed of a monster that walks outside the turn loop. Without a
    /// state it keeps the speed that the caller has always used.
    pub(super) fn travel_speed(&self, m: &Monster<'_>, from: u64, usual: u16) -> u16 {
        let stated = m.condition_state().is_some_and(|c| !c.rows.is_empty());
        if stated && self.in_wave(gates::COMBAT_CONDITIONS) {
            self.monster_speed(m, from)
        } else {
            usual
        }
    }

    /// The moves earned between two points of a slice, in pieces that end
    /// where a slowing state ends. `divisor` slows old webs.
    pub(super) fn earned_moves(
        &self,
        m: &Monster<'_>,
        from: u64,
        to: u64,
        speed: u16,
        divisor: u16,
    ) -> u64 {
        let mut ends: Vec<u64> = m
            .condition_state()
            .into_iter()
            .flat_map(|c| &c.rows)
            .map(|(&kind, row)| row.last(kind))
            .filter(|&end| from < end && end < to)
            .collect();
        ends.sort_unstable();
        let (mut at, mut speed, mut moves) = (from, speed, 0);
        for end in ends {
            moves += (end - at) * u64::from(speed);
            at = end;
            speed = self.monster_speed(m, at) / divisor.max(1);
        }
        moves + (to - at) * u64::from(speed)
    }

    /// The states of a monster that are active now, for a front end.
    pub fn monster_conditions(&self, m: &Monster<'_>) -> Vec<ConditionView> {
        let (now, epoch) = (self.elapsed_moves, self.effect_epoch());
        let data = self.map.catalog();
        m.condition_state()
            .into_iter()
            .flat_map(|c| &c.rows)
            .filter(|(&kind, row)| row.active(kind, now))
            .filter_map(|(&kind, row)| {
                Some(ConditionView {
                    kind,
                    level: row.level(data.effect_rule(kind.effect())?, epoch, kind, now),
                    remaining_moves: row.until.saturating_sub(now),
                })
            })
            .collect()
    }

    /// BN's immunities of a monster. One without a definition has none.
    fn monster_immune(&self, m: &Monster<'_>, kind: MonsterCondition) -> bool {
        let Some(def) = m.definition.or_else(|| self.monster_definition(m.kind)) else {
            return false;
        };
        let has = |flag: &str| m.has_monster_flag(flag) || def.flags.contains(flag);
        match kind {
            MonsterCondition::Blind => !has("SEES"),
            MonsterCondition::Deaf => !has("HEARS"),
            MonsterCondition::Paralyzed
            | MonsterCondition::Poisoned
            | MonsterCondition::BadlyPoisoned => {
                !has("WARM")
                    || !["flesh", "iflesh"]
                        .iter()
                        .any(|id| def.combat.materials.contains(*id))
            }
            MonsterCondition::Corroding => {
                has("ACIDPROOF")
                    || self
                        .monster_defenses(m)
                        .is_some_and(|c| c.immune(DamageType::Acid))
            }
            MonsterCondition::Zapped => self
                .monster_defenses(m)
                .is_some_and(|c| c.immune(DamageType::Electric)),
            MonsterCondition::Slimed | MonsterCondition::Emp => false,
        }
    }

    fn require_monster_states(&self) -> Result<()> {
        ensure!(
            self.in_wave(gates::COMBAT_CONDITIONS) && self.combat_enabled(),
            "monster states need combat and their rules"
        );
        Ok(())
    }

    /// Give the monster of spawn slot `slot` a state, or more of it. A zero
    /// `level` lets the effect choose.
    pub fn afflict_monster(
        &mut self,
        slot: usize,
        kind: MonsterCondition,
        seconds: u32,
        level: u16,
    ) -> Result<DoseOutcome> {
        self.require_monster_states()?;
        ensure!(
            kind != MonsterCondition::Zapped || self.has_bionic("bio_shock"),
            "missing electroshock unit"
        );
        ensure!(
            kind != MonsterCondition::Emp || self.in_wave(gates::COMBAT_EMP_ELECTRIC_FIELD),
            "EMP condition requires its rule wave"
        );
        let data = self.map.catalog();
        let rule = data
            .effect_rule(kind.effect())
            .context("missing effect of a monster state")?;
        let index = self.monster_index(slot).context("no such monster")?;
        let m = &self.zombies[index];
        if self.monster_immune(m, kind) {
            return Ok(DoseOutcome::Immune);
        }
        let (now, epoch) = (self.elapsed_moves, self.effect_epoch());
        let prior = m
            .condition_state()
            .and_then(|c| c.rows.get(&kind))
            .filter(|r| r.active(kind, now))
            // BN has removed a lingering state when its last turn ends.
            .filter(|r| !kind.lingers() || now < r.last(kind))
            .map(|r| {
                let left = r.until.saturating_sub(now).div_ceil(SECOND);
                // BN extends what the last turn has left, one move on.
                (left as u32, r.level(rule, epoch, kind, now + 1))
            });
        let (seconds, level) = rule.dose(prior, seconds, level);
        let zapped = MonsterCondition::Zapped;
        let emp = MonsterCondition::Emp;
        let rules = rules_hash(
            data,
            kind == zapped || m.has_state(zapped, now),
            kind == emp || m.has_state(emp, now),
        )?;
        let m = &mut self.zombies[index];
        let state = m
            .timers
            .state
            .conditions
            .get_or_insert_with(Default::default);
        state.rules = rules;
        state.rows.retain(|&k, r| now <= r.last(k));
        state.rows.insert(
            kind,
            Row {
                from: now,
                until: now + u64::from(seconds) * SECOND,
                level,
            },
        );
        let mon = m.kind.id().to_owned();
        let added = prior.is_none();
        self.lua_mon_effect(slot, &mon, kind.effect(), added);
        Ok(if added {
            DoseOutcome::Started
        } else {
            DoseOutcome::Extended
        })
    }

    /// Tie a monster. A new bond takes the place of an older one, as BN's
    /// tangling shot does. Pets and the ridden animal are left to their owner.
    pub fn bind_monster(&mut self, slot: usize, binding: Binding) -> Result<DoseOutcome> {
        self.require_monster_states()?;
        let index = self.monster_index(slot).context("no such monster")?;
        let (zapped, emp) = self.zombies[index]
            .condition_state()
            .map_or((false, false), |state| {
                (
                    state.rows.contains_key(&MonsterCondition::Zapped),
                    state.rows.contains_key(&MonsterCondition::Emp),
                )
            });
        let rules = rules_hash(self.map.catalog(), zapped, emp)?;
        // BN ties a friendly creature too, and it keeps still.
        if self.ridden_slot() == Some(slot) {
            return Ok(DoseOutcome::Immune);
        }
        let m = &mut self.zombies[index];
        let state = m
            .timers
            .state
            .conditions
            .get_or_insert_with(Default::default);
        state.rules = rules;
        m.credit = 0;
        Ok(if state.tied.replace(binding).is_some() {
            DoseOutcome::Extended
        } else {
            DoseOutcome::Started
        })
    }

    /// Cut a monster free. False if it was not tied. Returns any stored net or
    /// bolas item back to the monster's square.
    pub fn release_monster(&mut self, slot: usize) -> bool {
        let Some(index) = self.monster_index(slot) else {
            return false;
        };
        let held = self.zombies[index].bound().is_some();
        let pos = self.zombies[index].position;
        let dropped = self.zombies[index]
            .timers
            .state
            .conditions
            .as_deref_mut()
            .and_then(|state| {
                state.tied = None;
                state.tied_item.take()
            });
        self.prune_conditions(index, self.elapsed_moves);
        if let Some(item_id) = dropped {
            self.drop_tied_item(pos, &item_id);
        }
        held
    }

    pub(in crate::world) fn set_tied_item(&mut self, slot: usize, item_id: Option<String>) {
        let Some(index) = self.monster_index(slot) else {
            return;
        };
        if let Some(state) = self.zombies[index].timers.state.conditions.as_deref_mut() {
            if state.tied.is_some() {
                state.tied_item = item_id;
            }
        }
    }

    pub(in crate::world) fn tied_item_of<'b>(&self, m: &'b Monster<'_>) -> Option<&'b str> {
        m.condition_state()?.tied_item.as_deref()
    }

    pub(in crate::world) fn drop_tied_item(&mut self, at: Point, item_id: &str) {
        if self.in_wave(gates::COMBAT_DISABLING_AMMO) {
            let _ = self.place_single_by_id(at, item_id);
        }
    }

    /// Forget states that are over, and the slot with the last of them.
    fn prune_conditions(&mut self, index: usize, now: u64) {
        let owing = self.zombies[index].move_debt_hundredths() > 0;
        let mut removed = Vec::new();
        let slot = &mut self.zombies[index].timers.state.conditions;
        if let Some(state) = slot {
            state.rows.retain(|&kind, r| {
                let keep = now <= r.last(kind);
                if !keep {
                    removed.push(kind.effect());
                }
                keep
            });
            state.owes &= owing;
            if state.rows.is_empty() && state.tied.is_none() && !state.owes {
                *slot = None;
            } else if removed.contains(&"zapped") || removed.contains(&"emp") {
                state.rules = rules_hash(
                    self.map.catalog(),
                    state.rows.contains_key(&MonsterCondition::Zapped),
                    state.rows.contains_key(&MonsterCondition::Emp),
                )
                .expect("validated conditions");
            }
        }
        if !removed.is_empty() {
            let (slot, mon) = (
                self.zombies[index].spawn_index,
                self.zombies[index].kind.id().to_owned(),
            );
            for effect in removed {
                self.lua_mon_effect_removed(slot, &mon, effect);
            }
        }
    }

    /// One turn of a tied monster, in BN's order: a special attack or a shot,
    /// which does not ask for free limbs, and then a pull at the bonds. A
    /// monster that owes moves does neither. True lets it go on as a free one.
    pub(super) fn bound_turn(&mut self, index: usize, now: u64) -> bool {
        let m = &self.zombies[index];
        let slot = m.spawn_index;
        if m.credit == 0 {
            return false;
        }
        if m.disabled_until() <= now && m.webbed() == 0 && !self.bound_attack(index, now) {
            // BN's leap tests the bonds itself before it gives up, and a
            // monster that gets free there still has its turn.
            if self.monster_index(slot) == Some(index) && self.leap_ready(index, now) {
                self.struggle_bonds(index);
                if self.zombies[index].bound().is_none() {
                    return true;
                }
            }
        }
        if let Some(i) = self.monster_index(slot) {
            if self.zombies[i].move_debt_hundredths() == 0 {
                self.struggle_bonds(i);
            }
        }
        false
    }

    /// The shot or special of a tied monster. It cannot leap.
    fn bound_attack(&mut self, index: usize, now: u64) -> bool {
        if self.try_firearm(index, now) {
            return true;
        }
        let gap = |a: Point, b: Point| a.x.abs_diff(b.x).max(a.y.abs_diff(b.y));
        let m = &self.zombies[index];
        let distance = gap(m.position, self.player);
        let aim_mount = self.targets_mount(index, now);
        let attitude = if aim_mount {
            MonsterAttitude::Attack
        } else {
            m.attitude(self.player)
        };
        let sees = self
            .perceived_target(m, now)
            .or_else(|| self.pack_target(index, now))
            == Some(self.player);
        // BN drops an attack that fails and tries the next one, so whatever a
        // tied monster cannot use must not hide the others.
        let usable = |kind: SpecialAttack| {
            let willing = if kind == SpecialAttack::Rattle {
                attitude != MonsterAttitude::Friend || distance == 1
            } else {
                attitude == MonsterAttitude::Attack && sees
            };
            willing
                && kind != SpecialAttack::Leap
                && (!aim_mount
                    || kind.companion_projectile()
                    || matches!(kind, SpecialAttack::Acid | SpecialAttack::Boomer))
        };
        let mut ready = self.ready_special_where(index, now, distance, usable);
        // BN's lunge from afar starts in one turn of five.
        if distance > 1
            && matches!(ready, Some((SpecialAttack::Lunge, _)))
            && !self.tactics.as_mut().is_some_and(|t| t.lunge_ready())
        {
            ready = self.ready_special_where(index, now, distance, |kind| {
                kind != SpecialAttack::Lunge && usable(kind)
            });
        }
        let Some((kind, cost)) = ready else {
            return false;
        };
        // A lunge from afar only gains moves, which a tied monster loses.
        if kind != SpecialAttack::Lunge || distance == 1 {
            let m = &mut self.zombies[index];
            m.charge_moves(cost);
            let owes = m.move_debt_hundredths() > 0;
            if let Some(state) = m.timers.state.conditions.as_deref_mut() {
                state.owes = owes;
            }
        }
        self.use_special(index, kind, now);
        true
    }

    fn leap_ready(&self, index: usize, now: u64) -> bool {
        let m = &self.zombies[index];
        let kind = SpecialAttack::Leap;
        self.tactics.is_some()
            && !m.special_disabled(kind)
            && m.special_ready_at(kind).map_or(true, |at| at <= now)
            && self.monster_definition(m.kind).is_some_and(|def| {
                def.tactics
                    .available_with_projectiles(
                        self.advanced_tactics_enabled(),
                        self.combat_effects_enabled(),
                        self.native_companion_actions_enabled(),
                    )
                    .any(|(&k, _)| k == kind)
            })
    }

    /// One pull at the bonds. It costs the turn also when it works.
    fn struggle_bonds(&mut self, index: usize) {
        let m = &self.zombies[index];
        let Some(binding) = m.bound() else { return };
        // A pet keeps still. An imported map without combat draws nothing.
        if m.bn_friendly() || !self.combat_enabled() {
            return;
        }
        let slips = m
            .definition
            .or_else(|| self.monster_definition(m.kind))
            .is_some_and(slips_bonds);
        let force = u32::from(m.stats.melee_dice) * u32::from(m.stats.melee_dice_sides);
        if slips || self.combat_state().rolls.below(901) < release_chance(force, binding) {
            let pos = self.zombies[index].position;
            let dropped = {
                let slot = &mut self.zombies[index].timers.state.conditions;
                let item = slot.as_deref_mut().and_then(|state| {
                    state.tied = None;
                    state.tied_item.take()
                });
                if slot
                    .as_deref()
                    .is_some_and(|state| state.rows.is_empty() && !state.owes)
                {
                    *slot = None;
                }
                item
            };
            if let Some(item_id) = dropped {
                self.drop_tied_item(pos, &item_id);
            }
        }
    }

    /// The level of `corroding` on a monster that the second at `now` meets.
    pub(super) fn corrosion_level(&self, index: usize, now: u64) -> Option<u16> {
        let kind = MonsterCondition::Corroding;
        self.zombies[index]
            .condition_state()
            .and_then(|c| c.rows.get(&kind))
            .filter(|r| r.from < now && r.active(kind, now))
            .and_then(|r| {
                let rule = self.map.catalog().effect_rule(kind.effect())?;
                Some(r.level(rule, self.effect_epoch(), kind, now))
            })
    }

    /// The slots of the monsters that a poison acts on in the second `now`.
    pub(super) fn poisoned_slots(&mut self, kind: MonsterCondition, now: u64) -> Vec<usize> {
        let slots = self.affected_monsters(|m| m.condition_state().is_some());
        slots
            .into_iter()
            .filter(|&slot| {
                self.monster_index(slot).is_some_and(|i| {
                    let state = self.zombies[i].condition_state();
                    state
                        .and_then(|c| c.rows.get(&kind))
                        .is_some_and(|r| r.from < now && r.active(kind, now))
                })
            })
            .collect()
    }

    /// The acid of one second on every corroding monster, before it acts.
    pub(super) fn corrode_monsters(&mut self, now: u64) {
        if !self.combat_enabled() {
            return;
        }
        for slot in self.affected_monsters(|m| m.condition_state().is_some()) {
            let Some(index) = self.monster_index(slot) else {
                continue;
            };
            let level = self.corrosion_level(index, now);
            self.prune_conditions(index, now);
            if let Some(level) = level {
                if self.combat_state().rolls.below(10) < u64::from(level) {
                    self.apply_monster_hit(index, 1, KillCredit::Other);
                }
            }
        }
    }

    /// The deafness of the survivor, which a sense or ear protection asks.
    pub fn deafness(&self) -> Option<Deafness> {
        self.native_modifiers()
            .find(|e| e.id == "deaf")
            .map(|e| Deafness {
                level: e.intensity,
                seconds: (e.remaining_moves / SECOND) as u32,
            })
    }

    /// The share of every sound that the survivor still hears.
    pub fn hearing_factor(&self) -> f32 {
        self.deafness().map_or(1., Deafness::factor)
    }

    /// Make the survivor deaf, or deafer. Ear protection can refuse it.
    pub fn deafen(&mut self, seconds: u32) -> Result<DoseOutcome> {
        self.take_dose(Dose {
            id: "deaf",
            seconds,
            ..Dose::default()
        })
    }

    /// Blinded by the timed effect, as apart from bile and imported turns.
    pub(super) fn dazzled(&self) -> bool {
        self.dazzled_moves() > 0
    }

    /// Moves until the timed blindness is over, with its last turn.
    pub(super) fn dazzled_moves(&self) -> u64 {
        let last = SECOND - self.elapsed_moves % SECOND;
        self.native_modifiers()
            .filter(|e| e.id == "blind")
            .map(|e| match e.remaining_moves {
                0 => last,
                left => left + SECOND,
            })
            .max()
            .unwrap_or(0)
    }

    /// The longer of imported and timed blindness, without bile and spells.
    pub fn blind_moves(&self) -> u64 {
        self.native_blind_moves().max(self.dazzled_moves())
    }

    /// Who keeps a timed effect away, as BN's `Character::is_immune_effect`.
    pub(super) fn wards_off(&self, id: &str) -> bool {
        if self.in_wave(gates::RELIC_IMMUNE_EFFECTS) && self.enchantment_immune_effect(id) {
            return true;
        }
        let worn = |flags: &[&str]| {
            self.worn_armor_ids().any(|item| {
                self.instance(item)
                    .and_then(|i| self.item_definition(i.kind))
                    .is_some_and(|d| flags.iter().any(|f| d.flags.contains(*f)))
            })
        };
        match id {
            "spores" => self.has_mutation("M_IMMUNE"),
            "deaf" => self.has_bionic("bio_ears") || worn(&["DEAF", "PARTIAL_DEAF"]),
            "corroding" => {
                ["ACIDPROOF", "SLIMY", "VISCOUS"]
                    .iter()
                    .any(|t| self.has_mutation(t))
                    || self.hazard_immune(DamageType::Acid)
                    || worn(&["ACID_IMMUNE"])
            }
            _ => false,
        }
    }

    /// A net or bolas cannot tie a person. It knocks them down for a turn and
    /// leaves them stunned for 3 to 8. False if they keep their feet.
    pub fn entangle_survivor(&mut self) -> Result<bool> {
        ensure!(
            self.in_wave(gates::COMBAT_CONDITIONS) && self.combat_effects_enabled(),
            "a net needs combat effects and its rules"
        );
        let now = self.elapsed_moves;
        if self.martial_bonuses(self.weapon(), now).throw_immune {
            return Ok(false);
        }
        self.inflict(CombatCondition::Downed, now, 1);
        let stun = 3 + self.combat_state().rolls.below(6) as u16;
        self.inflict(CombatCondition::Dazed, now, stun);
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// BN draws rng(0, 900) against dice * sides * 1.5, halved for a net and
    /// doubled for bolas. Compare the whole-number form with those products.
    #[test]
    fn the_struggle_chance_is_bn_s_product() {
        use Binding::{Bolas, Loose, Net};
        for (force, expected) in [
            (9, [14, 7, 28]),
            (32, [49, 25, 97]),
            (6, [10, 5, 19]),
            (0, [1, 1, 1]),
            (10_000, [901, 901, 901]),
        ] {
            assert_eq!(
                [Loose, Net, Bolas].map(|b| release_chance(force, b)),
                expected
            );
        }
    }

    /// Acid starts at level 5 and loses one for every five seconds. A dose of
    /// D seconds ticks D + 1 times. Sum the levels over the ticks.
    #[test]
    fn corrosion_ticks_once_more_than_its_seconds() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let data = Catalog::load(&root).unwrap();
        let rule = data.effect_rule("corroding").unwrap();
        for (seconds, ticks, sum) in [(30, 31, 105), (5, 6, 7), (1, 2, 2), (0, 1, 1)] {
            let (_, level) = rule.dose(None, seconds, 0);
            let row = Row {
                from: 0,
                until: u64::from(seconds) * SECOND,
                level,
            };
            let kind = MonsterCondition::Corroding;
            let levels: Vec<u16> = (1..=40)
                .map(|s| s * SECOND)
                .filter(|&at| row.active(kind, at))
                .map(|at| row.level(rule, 0, kind, at))
                .collect();
            assert_eq!(levels.len(), ticks, "{seconds}");
            assert_eq!(levels.iter().sum::<u16>(), sum, "{seconds}");
        }
    }
}

#[cfg(test)]
mod world_tests {
    use super::*;
    use crate::{MapSpec, Point, Survivor, Wave};
    use serde_json::json;

    fn data() -> &'static Catalog {
        static DATA: std::sync::OnceLock<Catalog> = std::sync::OnceLock::new();
        DATA.get_or_init(|| {
            let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
            Catalog::load(&root).unwrap()
        })
    }

    fn yard(id: &str) -> World<'static> {
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["............"],"fill_ter":"t_floor"})).unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(data())).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.spawn_monster(Point { x: 9, y: 0 }, id).unwrap();
        w
    }

    /// The numbers of `monster::process_one_effect` on a zombie with speed 70
    /// and a dog with dodge 3. Give the states and read what the fight asks.
    #[test]
    fn states_lower_speed_hit_and_dodge() {
        use MonsterCondition::{Paralyzed, Slimed};
        let speed = |w: &World<'_>| w.monster_speed(&w.zombies[0], w.elapsed_moves);
        let mut w = yard("mon_zombie");
        assert_eq!(speed(&w), 70);
        w.afflict_monster(0, Paralyzed, 1_800, 2).unwrap();
        assert_eq!(speed(&w), 60);
        w.afflict_monster(0, Paralyzed, 1_800, 20).unwrap();
        assert_eq!(speed(&w), 18, "a quarter of the own speed is left");
        let mut w = yard("mon_zombie");
        w.afflict_monster(0, Slimed, 1, 0).unwrap();
        assert_eq!(speed(&w), 45);
        assert_eq!(w.condition_hit(&w.zombies[0], 100), -2.);
        // Two turns of 45 and then one of 70 in one long slice.
        let earned = w.earned_moves(&w.zombies[0], 0, 300, 45, 1);
        assert_eq!(earned, 200 * 45 + 100 * 70);
        w.zombies[0].timers.sap_until = 1_000;
        w.afflict_monster(0, Paralyzed, 60, 2).unwrap();
        assert_eq!(speed(&w), 18);

        let roll = |w: &World<'_>| {
            let m = &w.zombies[0];
            let stats = w.monster_defenses(m);
            w.dodge_roll_of(m, stats.as_deref(), w.elapsed_moves)
        };
        let mut w = yard("mon_dog");
        assert_eq!(roll(&w), 15);
        w.bind_monster(0, Binding::Loose).unwrap();
        assert_eq!(roll(&w), 7);
        w.afflict_monster(0, Slimed, 60, 0).unwrap();
        assert_eq!(roll(&w), 2);
        w.release_monster(0);
        assert_eq!(roll(&w), 5);
        w.zombies[0].timers.down_until = 100;
        assert_eq!(roll(&w), 0);

        let rule = data().effect_rule("paralyzepoison").unwrap();
        let levels = [1, 2, 3, 5, 6, 8, 9, 20].map(|n| rule.fight_values(n)[0]);
        assert_eq!(levels, [0, 0, -1, -1, -2, -2, -3, -6]);
    }

    /// The stun of the specials holds a monster like a bond does: it neither
    /// walks to the survivor nor strikes from the next square.
    #[test]
    fn a_stunned_monster_does_nothing() {
        for x in [1, 3] {
            let mut w = yard("mon_zombie");
            w.zombies[0].position = Point { x, y: 0 };
            w.zombies[0].timers.stunned_until = 1_000;
            let hp = w.hp;
            for _ in 0..9 {
                w.advance_time(100).unwrap();
                assert_eq!((w.zombies[0].position.x, w.hp), (x, hp));
            }
        }
    }

    /// BN's trap check of a monster uses its own dodge, without the states.
    /// Step on a pit with the same dice, once slimed and once not.
    #[test]
    fn states_do_not_change_the_dodge_against_a_trap() {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows":["....^......."],"fill_ter":"t_floor","terrain":{"^":"t_pit"}
        }))
        .unwrap();
        let step = |seed, slimed| {
            let mut w = World::new(spec.build(data()).unwrap(), Point { x: 0, y: 0 }).unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            w.set_survivor(Survivor::new(data())).unwrap();
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w.enable_ranged().unwrap();
            w.enable_traps(seed).unwrap();
            w.spawn_monster(Point { x: 9, y: 0 }, "mon_dog").unwrap();
            if slimed {
                w.afflict_monster(0, MonsterCondition::Slimed, 60, 0)
                    .unwrap();
            }
            w.zombies[0].position = Point { x: 4, y: 0 };
            w.on_monster_trap(0, 0);
            w.zombies.first().map_or(0, |m| m.hp)
        };
        let plain: Vec<_> = (0..64).map(|seed| step(seed, false)).collect();
        assert!(plain.iter().any(|&hp| hp != plain[0]), "{plain:?}");
        assert_eq!(
            (0..64).map(|seed| step(seed, true)).collect::<Vec<_>>(),
            plain
        );
    }

    /// A tie is no stun: a technique without stun or fall leaves the grip of
    /// a tied monster on the survivor.
    #[test]
    fn a_technique_leaves_the_grip_of_a_tied_monster() {
        let mut w = yard("mon_zombie");
        w.enable_monster_tactics().unwrap();
        w.zombies[0].position = Point { x: 1, y: 0 };
        for _ in 0..60 {
            if w.grabbed() {
                break;
            }
            w.advance_time(100).unwrap();
        }
        assert!(w.grabbed());
        w.bind_monster(0, Binding::Loose).unwrap();
        let mut effects = data().techniques().next().expect("technique").effects;
        (effects.stun, effects.down, effects.disarm) = (0, 0, false);
        let now = w.elapsed_moves;
        w.martial_effects(0, effects, now, &mut crate::world::Random(1));
        assert!(w.grabbed());
    }

    /// Acid that sticks in the middle of a long action starts in that
    /// second, as if the time passed turn by turn. Run the environment over
    /// six seconds at once and one second at a time, and compare the burns.
    #[test]
    fn acid_of_a_long_action_starts_in_the_second_of_the_contact() {
        let burns = |step: u64| {
            let mut w = yard("mon_zombie");
            w.enable_needs().unwrap();
            w.enable_disease_progression().unwrap();
            w.enable_parasites().unwrap();
            w.enable_environment(crate::Calendar::new(0, 12, 14).unwrap(), 42)
                .unwrap();
            w.enable_thermoregulation().unwrap();
            w.enable_hazard_fields().unwrap();
            w.add_field(Point { x: 0, y: 0 }, crate::FieldKind::Acid, 3)
                .unwrap();
            for start in (0..600).step_by(step as usize) {
                w.elapsed_moves = start + step;
                w.advance_environment(start);
            }
            w.native_modifiers()
                .filter(|e| e.id == "corroding")
                .map(|e| (e.part.to_owned(), e.remaining_moves, e.intensity))
                .collect::<Vec<_>>()
        };
        let short = burns(100);
        assert!(!short.is_empty());
        assert_eq!(burns(600), short);
    }

    /// A dose at the moment of a decay extends what is left: BN has already
    /// taken the level away. Give paralysis again after ten minutes.
    #[test]
    fn a_new_dose_extends_the_faded_level() {
        let mut w = yard("mon_zombie");
        w.afflict_monster(0, MonsterCondition::Paralyzed, 1_800, 2)
            .unwrap();
        w.elapsed_moves = 600 * SECOND;
        w.afflict_monster(0, MonsterCondition::Paralyzed, 60, 0)
            .unwrap();
        let state = w.zombies[0].condition_state().unwrap();
        assert_eq!(state.rows[&MonsterCondition::Paralyzed].level, 2);
    }

    /// BN's blindness from a save lasts in its released form, so the new
    /// slot refuses a second copy of it.
    #[test]
    fn a_save_brings_no_blindness_into_the_slot() {
        let mut w = yard("mon_zombie");
        let blind = ImportedConditions {
            rows: [(MonsterCondition::Blind, (9, 1))].into(),
            tied: None,
        };
        assert!(blind.apply(&mut w.zombies[0], data()).is_err());
    }

    /// BN's coded specials test the dodge with `get_hit`, which counts the
    /// states. Its data attacks use the plain skill. Roll the same dice with
    /// and without slime and compare the attack rolls.
    #[test]
    fn slime_weakens_the_coded_specials_only() {
        let rolls = |special, slimed| {
            (0..16)
                .map(|seed| {
                    let mut w = yard("mon_zombie");
                    w.enable_monster_tactics().unwrap();
                    w.zombies[0].position = Point { x: 1, y: 0 };
                    if slimed {
                        w.afflict_monster(0, MonsterCondition::Slimed, 60, 0)
                            .unwrap();
                    }
                    w.combat_state().rolls = crate::world::Random(seed);
                    w.monster_strike(0, 0, special);
                    w.combat_report().unwrap().attacks[0].attack_roll
                })
                .collect::<Vec<_>>()
        };
        for coded in [SpecialAttack::Smash, SpecialAttack::Grab] {
            assert_ne!(rolls(Some(coded), false), rolls(Some(coded), true));
        }
        let data = Some(SpecialAttack::Scratch);
        assert_eq!(rolls(data, false), rolls(data, true));
    }

    /// BN tries the next attack when one fails. The mothman's leap comes first
    /// and a tied monster cannot leap, so tie an angry one and see that it
    /// still shrieks.
    #[test]
    fn a_leap_does_not_hide_the_shriek_of_a_tied_monster() {
        let mut w = yard("mon_mothman");
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_combat_effects().unwrap();
        w.zombies[0].position = Point { x: 3, y: 0 };
        // Without its own definition a monster attacks on sight.
        w.zombies[0].definition = None;
        w.bind_monster(0, Binding::Bolas).unwrap();
        w.advance_time(100).unwrap();
        let used = |kind| w.zombies[0].special_ready_at(kind).is_some();
        assert!(used(SpecialAttack::ShriekAlert));
        assert!(!used(SpecialAttack::Leap));
    }

    /// A map that was loaded without combat keeps a tie and draws nothing.
    #[test]
    fn a_tie_waits_without_combat() {
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["............"],"fill_ter":"t_floor"})).unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.spawn_monster(Point { x: 9, y: 0 }, "mon_zombie").unwrap();
        let tie = ImportedConditions {
            rows: BTreeMap::new(),
            tied: Some(Binding::Loose),
        };
        tie.apply(&mut w.zombies[0], data()).unwrap();
        w.zombies[0].earn_moves(100 * 100);
        assert!(!w.bound_turn(0, 100));
        assert_eq!(w.zombies[0].bound(), Some(Binding::Loose));
    }

    /// A fallen monster has no dodge against a shot or a throw. Off the map a
    /// slimed one walks slower, and one without states keeps its usual speed.
    #[test]
    fn a_fall_stops_the_dodge_and_slime_slows_travel() {
        let mut w = yard("mon_dog");
        let speed = w.zombies[0].stats.speed;
        assert_eq!(w.travel_speed(&w.zombies[0], 0, speed), speed);
        w.afflict_monster(0, MonsterCondition::Slimed, 60, 0)
            .unwrap();
        assert_eq!(w.travel_speed(&w.zombies[0], 0, speed), speed - 25);
        assert!(w.monster_dodge(&w.zombies[0], 3, 0) > 0.);
        w.zombies[0].timers.down_until = 100;
        assert_eq!(w.monster_dodge(&w.zombies[0], 3, 0), 0.);
    }

    /// Paralysis loses a level at each full ten minutes of the calendar.
    #[test]
    fn paralysis_fades_on_the_ten_minute_clock() {
        let rule = data().effect_rule("paralyzepoison").unwrap();
        let row = Row {
            from: 0,
            until: 600 * SECOND,
            level: 2,
        };
        let level = |epoch, second: u64| {
            row.level(rule, epoch, MonsterCondition::Paralyzed, second * SECOND)
        };
        assert_eq!([level(43_300, 500), level(43_300, 501)], [2, 1]);
    }
}
