//! The timed effects of the survivor, from a BN save or from play. This is
//! their only store: sum the bonuses, roll the symptoms and list the effects
//! from here.
//!
//! An effect is a span of whole seconds since the start of the game. Nothing
//! counts down, so previews, long waits and replays of a save agree. A dose
//! ends the old span and starts a longer one. An imported game saves only the
//! hash of its first spans. The first dose or removal in play makes the spans
//! themselves part of the save.
//!
//! From wave 2 an effect also acts in the second in which its time runs out,
//! as in BN, and is gone one second later.

mod bonuses;
pub use bonuses::NativeModifier;

use super::{bn_save::BODY, World, MOVES_PER_TURN};
use crate::{fingerprint::Fingerprint, Catalog, ModifierRule};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, sync::Arc};

const SECOND: u64 = MOVES_PER_TURN as u64;
const WAVE: u16 = 2;
pub(in crate::world) const WHOLE_BODY: &str = "num_bp";
/// More live effects than any fight can leave. It bounds a damaged save.
const MOST: usize = 4096;

/// One dose of a timed effect. The part uses the BN name of a body part.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Dose<'a> {
    pub id: &'a str,
    pub seconds: u32,
    pub part: Option<&'a str>,
    /// Zero lets the effect choose its level.
    pub intensity: u16,
}

/// What a dose did.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DoseOutcome {
    Started,
    /// The effect was already active on this part.
    Extended,
    /// Another active effect keeps this one away.
    Blocked,
    Immune,
}

/// What BN says about the level of an effect while its time passes.
pub(super) struct Fading {
    pub(super) intensity_period: u32,
    pub(super) decay_tick: u32,
    pub(super) decay_step: i16,
    pub(super) max_intensity: u16,
    pub(super) max_duration: u32,
}

impl Fading {
    /// The level `age` seconds after the effect had `seconds` left at
    /// `intensity`. `start` is the calendar second of that moment.
    pub(super) fn level(&self, (seconds, intensity): (u32, u16), start: u64, age: u64) -> u16 {
        // BN deserializes the saved intensity verbatim. The first duration
        // change replaces it for effects with an intensity-duration factor.
        if age == 0 {
            return intensity;
        }
        if self.intensity_period > 0 {
            let remaining = u64::from(seconds).saturating_sub(age);
            return (remaining / u64::from(self.intensity_period) + 1)
                .min(u64::from(self.max_intensity.max(1))) as u16;
        }
        if self.decay_tick == 0 || intensity == 1 || self.max_duration == 0 {
            return intensity;
        }
        // effect::decay checks for a full timer before its first decrement.
        let first = start + u64::from(seconds == self.max_duration);
        let tick = u64::from(self.decay_tick);
        let steps = (start + age) / tick - first / tick;
        (i64::from(intensity) + steps as i64 * i64::from(self.decay_step))
            .clamp(1, i64::from(self.max_intensity.max(1))) as u16
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Span {
    id: String,
    part: String,
    start: u64,
    seconds: u32,
    intensity: u16,
    /// The first second without the effect when it did not run out.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    cut: Option<u64>,
    /// Its aftereffect is already a span of its own, or a longer dose brings
    /// it. Such a span is over, so a save never has one.
    #[serde(skip)]
    settled: bool,
}

impl Span {
    pub(super) fn new(id: &str, part: &str, start: u64, (seconds, intensity): (u32, u16)) -> Self {
        Self {
            id: id.into(),
            part: part.into(),
            start,
            seconds,
            intensity,
            cut: None,
            settled: false,
        }
    }

    fn end(&self) -> u64 {
        self.start + u64::from(self.seconds)
    }

    fn poison(&self) -> bool {
        matches!(self.id.as_str(), "poison" | "badpoison")
    }

    fn is(&self, id: &str, part: &str) -> bool {
        self.id == id && self.part == part
    }

    /// The first second without the effect.
    fn gone(&self, lingers: bool) -> u64 {
        let end = self.end() + u64::from(lingers);
        self.cut.map_or(end, |cut| cut.min(end))
    }

    fn active(&self, second: u64, lingers: bool) -> bool {
        self.start <= second && second < self.gone(lingers)
    }

    fn cut(&mut self, second: u64) {
        self.cut = Some(self.cut.map_or(second, |cut| cut.min(second)));
    }

    /// The level after `age` seconds. `start` is a calendar second.
    pub(super) fn level(&self, rule: &ModifierRule, start: u64, age: u64) -> u16 {
        let fading = Fading {
            intensity_period: rule.intensity_period,
            decay_tick: rule.decay_tick,
            decay_step: rule.decay_step,
            max_intensity: rule.max_intensity,
            max_duration: rule.max_duration,
        };
        fading.level((self.seconds, self.intensity), start, age)
    }
}

#[derive(Clone, Debug)]
pub(super) struct Schedule {
    /// The calendar second in which the game started.
    pub(super) turn: u64,
    pub(super) symptom_end: u64,
    /// The hash of the imported effects.
    pub(super) rules: Option<u64>,
    lingers: bool,
    /// Play changed the effects, so a save must hold them.
    played: bool,
    /// What happened so far, without aftereffects that are still to come.
    rows: Vec<Span>,
    /// The rows and every aftereffect they lead to.
    spans: Vec<Span>,
    /// Effects of the import without any behaviour here. Nothing but their
    /// time passes, so a save need not hold them.
    pub(super) dormant: Vec<super::survivor_effects::Dormant>,
}

impl Schedule {
    #[cfg(feature = "lua")]
    pub(in crate::world) fn active_rows(
        &self,
        second: u64,
    ) -> impl Iterator<Item = (&str, &str, u16)> + '_ {
        let lingers = self.lingers;
        self.rows
            .iter()
            .filter(move |row| row.active(second, lingers))
            .map(|row| (row.id.as_str(), row.part.as_str(), row.intensity))
    }
}

/// The part of a snapshot that play adds to the imported effects.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SavedAilments {
    spans: Vec<Span>,
    rules: u64,
}

impl SavedAilments {
    /// Each effect of the save with the time that one of its doses lasts.
    pub(super) fn doses(&self) -> impl Iterator<Item = (&str, u32)> {
        self.spans
            .iter()
            .map(|span| (span.id.as_str(), span.seconds))
    }
}

impl Schedule {
    fn new(turn: u64) -> Self {
        Self {
            turn,
            symptom_end: 0,
            rules: None,
            lingers: true,
            played: false,
            rows: Vec::new(),
            spans: Vec::new(),
            dormant: Vec::new(),
        }
    }

    pub(super) fn imported(
        data: &Catalog,
        turn: u64,
        rules: u64,
        rows: Vec<Span>,
        lingers: bool,
    ) -> Self {
        let mut schedule = Self {
            rules: Some(rules),
            lingers,
            rows,
            ..Self::new(turn)
        };
        if lingers {
            for id in schedule
                .rows
                .iter()
                .map(|r| r.id.clone())
                .collect::<Vec<_>>()
            {
                schedule.expel(data.effect_rule(&id).expect("checked import"), 0);
            }
        }
        schedule.compile(data);
        schedule
    }

    /// Play effects of an import from its first second, like a dose.
    pub(super) fn keep(&mut self, data: &Catalog, rows: Vec<Span>) {
        self.rows.extend(rows);
        self.compile(data);
    }

    /// End what a new effect drives out. BN does this one turn later.
    fn expel(&mut self, rule: &ModifierRule, second: u64) {
        let lingers = self.lingers;
        for row in &mut self.rows {
            if rule.dosing.removes.contains(&row.id) && row.active(second, lingers) {
                row.cut(second + 1);
            }
        }
    }

    /// The rows with every aftereffect that starts up to `until`.
    fn timeline(&self, data: &Catalog, until: u64) -> Vec<Span> {
        let mut spans = self.rows.clone();
        let mut after: Vec<_> = self
            .rows
            .iter()
            .filter_map(|row| self.aftereffect(data, row))
            .filter(|&(start, ..)| start <= until)
            .collect();
        after.sort_unstable();
        for (start, id, seconds) in after {
            let rule = data.effect_rule(id).expect("checked aftereffect");
            // A second dose extends an existing whole-body comedown. Never
            // count overlapping doses twice or extend an expired interval.
            let prior = spans
                .iter_mut()
                .rev()
                .find(|s| s.is(id, WHOLE_BODY) && s.active(start, self.lingers))
                .map(|s| {
                    // Keep the original time visible up to this instant.
                    s.cut = Some(start);
                    ((s.end() - start) as u32, s.intensity)
                });
            let dose = rule.dose(prior, seconds, 1);
            spans.push(Span::new(id, WHOLE_BODY, start, dose));
        }
        spans
    }

    fn aftereffect<'c>(&self, data: &'c Catalog, row: &Span) -> Option<(u64, &'c str, u32)> {
        let rule = data.effect_rule(&row.id).expect("known effect");
        let (id, seconds) = rule.after.as_ref().filter(|_| !row.settled)?;
        let end = row.cut.unwrap_or(row.end()) + u64::from(self.lingers);
        Some((end, id, *seconds))
    }

    fn compile(&mut self, data: &Catalog) {
        self.spans = self.timeline(data, u64::MAX);
        self.symptom_end = self
            .spans
            .iter()
            .filter(|s| {
                let rule = data.effect_rule(&s.id).expect("known effect");
                !rule.symptoms.is_empty()
            })
            .map(|s| s.gone(self.lingers || s.poison()))
            .max()
            .unwrap_or(0);
    }

    /// Turn the aftereffects that have started into rows, so that a dose or a
    /// treatment can change them like any other effect.
    fn settle(&mut self, data: &Catalog, second: u64) {
        let mut rows = self.timeline(data, second);
        for (row, old) in rows.iter_mut().zip(&self.rows) {
            row.settled |= self
                .aftereffect(data, old)
                .is_some_and(|(start, ..)| start <= second);
        }
        self.rows = rows;
    }

    fn fingerprint(&self, data: &Catalog) -> Result<u64> {
        let mut used = BTreeSet::new();
        for row in &self.rows {
            let rule = data.effect_rule(&row.id).context("unknown timed effect")?;
            used.insert(row.id.as_str());
            used.extend(rule.after.as_ref().map(|(id, _)| id.as_str()));
        }
        let mut hash = Fingerprint::new();
        for id in used {
            let rule = data.effect_rule(id).context("missing aftereffect")?;
            hash.record(&(id, rule, &rule.symptoms, &rule.dosing))?;
        }
        Ok(hash.finish())
    }
}

fn main_part(part: &str) -> &str {
    match part {
        "eyes" | "mouth" => "head",
        "hand_l" => "arm_l",
        "hand_r" => "arm_r",
        "foot_l" => "leg_l",
        "foot_r" => "leg_r",
        part => part,
    }
}

impl World<'_> {
    /// The calendar second in which the game started.
    pub(super) fn effect_epoch(&self) -> u64 {
        match (&self.native_modifiers, &self.environment) {
            (Some(schedule), _) => schedule.turn,
            (None, Some(e)) => e.calendar.seconds(0),
            (None, None) => 0,
        }
    }

    /// Whether play can add and remove timed effects in this game.
    pub fn ailments_enabled(&self) -> bool {
        self.in_wave(WAVE)
            && self.injuries.is_some()
            && self
                .needs()
                .is_some_and(|n| n.effect_symptoms.is_some() && n.infestation.is_some())
    }

    /// Give the survivor a timed effect, or more of one that is active.
    pub fn take_dose(&mut self, dose: Dose<'_>) -> Result<DoseOutcome> {
        self.dose_at(dose, self.elapsed_moves / SECOND)
    }

    /// The same for a contact in the course of a longer action.
    pub(in crate::world) fn dose_at(&mut self, dose: Dose<'_>, second: u64) -> Result<DoseOutcome> {
        let data = self.map.catalog();
        ensure!(
            self.ailments_enabled() && self.hp > 0,
            "timed effects need a live survivor with the rules of wave {WAVE}"
        );
        ensure!(
            second <= self.elapsed_moves / SECOND,
            "a dose cannot be taken in advance"
        );
        let id = dose.id;
        let rule = data
            .effect_rule(id)
            .filter(|rule| self.in_wave(rule.wave))
            .with_context(|| format!("unknown timed effect {id}"))?;
        let part = dose.part.unwrap_or(WHOLE_BODY);
        ensure!(BODY.contains(&part), "unknown body part {part}");
        let part = if rule.dosing.main_part {
            main_part(part)
        } else {
            part
        };
        if self.wards_off(id) {
            return Ok(DoseOutcome::Immune);
        }
        let mut next = self.schedule_for_change();
        let second = self.first_untreated(id, second).max(
            next.rows
                .iter()
                .filter(|r| r.is(id, part))
                .map(|r| r.start)
                .max()
                .unwrap_or(0),
        );
        next.settle(data, second);
        let (turn, lingers) = (next.turn, next.lingers);
        let active = |row: &Span| row.active(second, lingers) && !self.treated(row, second);
        let prior = next.rows.iter().rposition(|r| r.is(id, part) && active(r));
        if prior.is_none()
            && next.rows.iter().filter(|r| active(r)).any(|r| {
                data.effect_rule(&r.id)
                    .is_some_and(|rule| rule.dosing.refuses(id))
            })
        {
            return Ok(DoseOutcome::Blocked);
        }
        // What already drives the old dose out takes the new one with it.
        let expelled = prior.and_then(|i| next.rows[i].cut);
        let left = prior.map(|i| {
            let row = &mut next.rows[i];
            let level = row.level(rule, turn + row.start, second - row.start);
            row.cut(second);
            // The longer effect inherits the aftereffect.
            row.settled = rule.after.is_some();
            ((row.end() - second) as u32, level)
        });
        #[cfg(feature = "lua")]
        let expelled_rows: Vec<(String, String, u16)> = if self.lua_hears_effect_removed() {
            next.rows
                .iter()
                .filter(|row| rule.dosing.removes.contains(&row.id) && row.active(second, lingers))
                .map(|row| (row.id.clone(), row.part.clone(), row.intensity))
                .collect()
        } else {
            Vec::new()
        };
        next.expel(rule, second);
        // A burn of the old timer of the same part goes on in this span.
        let carried = self.old_corrosion(id, part);
        let added = dose.seconds.saturating_add(u32::from(carried));
        let (seconds, intensity) = rule.dose(left, added, dose.intensity);
        next.rows.push(Span {
            cut: expelled,
            ..Span::new(id, part, second, (seconds, intensity))
        });
        self.adopt_schedule(next);
        #[cfg(feature = "lua")]
        for (eff_id, eff_part, eff_int) in expelled_rows {
            self.lua_on_effect_removed(&eff_id, &eff_part, eff_int);
        }
        if carried > 0 {
            self.clear_old_corrosion(part);
        }
        self.follow_moods(rule.dosing.removes.iter().map(String::as_str).chain([id]));
        if left.is_some() {
            return Ok(DoseOutcome::Extended);
        }
        self.symptom_onset(rule, part, intensity, second);
        #[cfg(feature = "lua")]
        self.lua_on_effect_added(id, part, intensity);
        Ok(DoseOutcome::Started)
    }

    /// BN's add_effect with a duration below zero: take time off an active
    /// effect. Return whether there was one.
    pub(super) fn shorten_effect(&mut self, id: &str, seconds: u32, second: u64) -> bool {
        let data = self.map.catalog();
        let Some(rule) = data.effect_rule(id) else {
            return false;
        };
        let mut next = self.schedule_for_change();
        next.settle(data, second);
        let lingers = next.lingers;
        let Some(i) = next
            .rows
            .iter()
            .rposition(|r| r.id == id && r.active(second, lingers) && !self.treated(r, second))
        else {
            return false;
        };
        let row = &mut next.rows[i];
        let left = (row.end().saturating_sub(second)) as u32;
        let part = row.part.clone();
        row.cut(second);
        if left > seconds {
            row.settled = rule.after.is_some();
            let (left, level) = rule.dose(None, left - seconds, 0);
            next.rows.push(Span::new(id, &part, second, (left, level)));
        }
        self.adopt_schedule(next);
        true
    }

    /// End an effect early, on one part or everywhere. What follows it in BN
    /// also follows here. Return whether there was anything to end.
    pub fn end_effect(&mut self, id: &str, part: Option<&str>) -> Result<bool> {
        ensure!(
            self.ailments_enabled(),
            "timed effects need the rules of wave {WAVE}"
        );
        let second = self.elapsed_moves / SECOND;
        let mut next = self.schedule_for_change();
        next.settle(self.map.catalog(), second);
        let lingers = next.lingers;
        let mut ended = false;
        #[cfg(feature = "lua")]
        let mut removed = Vec::new();
        for row in &mut next.rows {
            if row.id == id
                && part.map_or(true, |part| row.part == part)
                && row.active(second, lingers)
                && !self.treated(row, second)
            {
                row.cut(second);
                ended = true;
                #[cfg(feature = "lua")]
                removed.push((row.id.clone(), row.part.clone(), row.intensity));
            }
        }
        if ended {
            self.adopt_schedule(next);
            self.follow_moods([id]);
            #[cfg(feature = "lua")]
            for (eff_id, eff_part, eff_int) in removed {
                self.lua_on_effect_removed(&eff_id, &eff_part, eff_int);
            }
        }
        Ok(ended)
    }

    /// Shorten an active whole-body effect by `seconds`. Never starts one.
    pub(in crate::world) fn trim_whole_effect(&mut self, id: &str, seconds: u32) {
        if seconds == 0 || !self.ailments_enabled() {
            return;
        }
        let now = self.elapsed_moves / SECOND;
        let Some(old) = self.native_modifiers.as_deref() else {
            return;
        };
        let mut next = old.clone();
        next.settle(self.map.catalog(), now);
        let lingers = next.lingers;
        let mut changed = false;
        for row in &mut next.rows {
            if row.id == id
                && row.part == WHOLE_BODY
                && row.active(now, lingers)
                && !self.treated(row, now)
            {
                let end = row.end();
                let new_end = end.saturating_sub(u64::from(seconds));
                if new_end <= now {
                    row.cut(now);
                } else {
                    row.seconds = (new_end - row.start) as u32;
                }
                changed = true;
            }
        }
        if changed {
            self.adopt_schedule(next);
            self.follow_moods([id]);
        }
    }

    /// The mood of a drug is part of the mood ledger, and its clock is here.
    /// Tell the ledger what is left of each of these effects.
    fn follow_moods<'i>(&mut self, ids: impl IntoIterator<Item = &'i str>) {
        let data = self.map.catalog();
        let now = self.elapsed_moves / SECOND;
        // The ledger still subtracts the time of a running action.
        let counted = self.ledger_clock.map_or(now, |start| start / SECOND);
        let (Some(schedule), Some(training)) = (&self.native_modifiers, &mut self.training) else {
            return;
        };
        for id in ids {
            let prozac = matches!(id, "took_prozac" | "took_prozac_bad");
            let mood = data.effect_mood(id);
            let (Some(rule), true) = (data.effect_rule(id), mood.is_some() || prozac) else {
                continue;
            };
            let live = schedule
                .rows
                .iter()
                .filter(|row| row.id == id && row.cut.is_none() && row.end() > now)
                .max_by_key(|row| row.end())
                .map(|row| {
                    let age = now.saturating_sub(row.start);
                    let level = row.level(rule, schedule.turn + row.start, age);
                    ((row.end() - counted) as u32, level.max(1))
                });
            training.follow_drug(id, mood, live);
        }
    }

    /// Remaining active seconds for `(id, part)` in the timed-effect schedule.
    pub(in crate::world) fn part_effect_remaining(&self, id: &str, part: &str) -> Option<u32> {
        let schedule = self.native_modifiers.as_deref()?;
        let now = self.elapsed_moves / SECOND;
        schedule
            .rows
            .iter()
            .filter(|row| row.id == id && row.part == part && row.active(now, schedule.lingers))
            .map(|row| row.end().saturating_sub(now) as u32)
            .max()
            .filter(|&left| left > 0)
    }

    /// The seconds left of `id` on `part` when the second that ends at
    /// `second` began, for a row that was there before.
    pub(in crate::world) fn part_effect_during(
        &self,
        id: &str,
        part: &str,
        second: u64,
    ) -> Option<u32> {
        let schedule = self.native_modifiers.as_deref()?;
        let before = second.checked_sub(1)?;
        schedule
            .rows
            .iter()
            .filter(|row| row.id == id && row.part == part)
            .filter(|row| row.active(before, schedule.lingers))
            .map(|row| row.end().saturating_sub(before) as u32)
            .max()
            .filter(|&left| left > 0)
    }

    fn schedule_for_change(&self) -> Schedule {
        self.native_modifiers
            .as_deref()
            .cloned()
            .unwrap_or_else(|| Schedule::new(self.effect_epoch()))
    }

    fn adopt_schedule(&mut self, mut schedule: Schedule) {
        schedule.played = true;
        schedule.compile(self.map.catalog());
        self.native_modifiers = Some(Arc::new(schedule));
        // Antitoxin also changes how fast an infected survivor moves.
        if self.fungal_infections_enabled() {
            self.refresh_fungal_penalty();
        }
    }

    /// Whether fungicide or a spell cleared the span away. Those treatments
    /// record when they worked. A later contact starts a new span. Only the
    /// first fungicide needs this, a later one ends the spans like any effect.
    fn treated(&self, span: &Span, second: u64) -> bool {
        self.cleared_modifier_at(&span.id, second)
            && !(span.start > 0 && self.cleared_modifier_at(&span.id, span.start - 1))
    }

    /// A treatment clears its whole second, so a new contact waits it out.
    fn first_untreated(&self, id: &str, second: u64) -> u64 {
        let just_now = self.cleared_modifier_at(id, second)
            && !(second > 0 && self.cleared_modifier_at(id, second - 1));
        second + u64::from(just_now)
    }

    /// The body parts that spores covered in an earlier second. `cleared` is
    /// the second of the first fungicide, which ended all spores before it.
    pub(super) fn spores_at(&self, second: u64, cleared: Option<u64>) -> usize {
        self.native_modifiers.as_ref().map_or(0, |schedule| {
            schedule
                .spans
                .iter()
                .filter(|span| {
                    span.id == "spores"
                        && span.active(second, schedule.lingers)
                        && cleared.map_or(true, |at| second < at || at < span.start)
                })
                .count()
        })
    }

    /// Forget effects that are over.
    pub(super) fn retire_ailments(&mut self) {
        let now = self.elapsed_moves / SECOND;
        let Some(old) = self.native_modifiers.as_deref().filter(|s| s.played) else {
            return;
        };
        if old.spans.iter().any(|span| span.gone(old.lingers) <= now) {
            #[cfg(feature = "lua")]
            let expired_rows: Vec<(String, String, u16)> = if self.lua_hears_effect_removed() {
                old.rows
                    .iter()
                    .filter(|row| row.gone(old.lingers) <= now)
                    .map(|row| (row.id.clone(), row.part.clone(), row.intensity))
                    .collect()
            } else {
                Vec::new()
            };
            let mut next = self.remaining(old);
            next.compile(self.map.catalog());
            self.native_modifiers =
                (next.rules.is_some() || !next.rows.is_empty()).then(|| Arc::new(next));
            #[cfg(feature = "lua")]
            for (eff_id, eff_part, eff_int) in expired_rows {
                self.lua_on_effect_removed(&eff_id, &eff_part, eff_int);
            }
        }
    }

    /// The schedule without effects that are over. The fungal record refers to
    /// spores that infected the survivor and to what a treatment cleared, so
    /// those stay.
    fn remaining(&self, schedule: &Schedule) -> Schedule {
        let now = self.elapsed_moves / SECOND;
        let data = self.map.catalog();
        let mut next = schedule.clone();
        next.settle(data, now);
        let mut rows = std::mem::take(&mut next.rows);
        rows.retain(|row| {
            // Early removal delays an aftereffect by one more second.
            row.gone(next.lingers) > now
                || next.aftereffect(data, row).is_some()
                || self.witness(row)
        });
        next.rows = rows;
        next
    }

    /// Whether a fungal record refers to this span.
    fn witness(&self, span: &Span) -> bool {
        self.fungal_infections_enabled()
            && match span.id.as_str() {
                "spores" => self.records_spores_in(span.start..span.gone(true)),
                "poison" | "badpoison" => {
                    let last = span.gone(true).saturating_sub(1);
                    span.start <= last && self.treated(span, last)
                }
                _ => false,
            }
    }

    pub(super) fn save_ailments(&self) -> Result<Option<SavedAilments>> {
        let Some(played) = self.native_modifiers.as_deref().filter(|s| s.played) else {
            return Ok(None);
        };
        // A dose can follow effects that ended since the last second passed.
        let left = self.remaining(played);
        if left.rules.is_none() && left.rows.is_empty() {
            return Ok(None);
        }
        Ok(Some(SavedAilments {
            rules: left.fingerprint(self.map.catalog())?,
            spans: left.rows,
        }))
    }

    /// Replace the initial effects by those of a snapshot. The clock and the
    /// survivor must already be restored.
    pub(super) fn restore_ailments(&mut self, saved: Option<&SavedAilments>) -> Result<()> {
        let Some(saved) = saved else {
            return Ok(());
        };
        ensure!(self.ailments_enabled(), "timed effects from a later wave");
        let data = self.map.catalog();
        let now = self.elapsed_moves / SECOND;
        ensure!(saved.spans.len() <= MOST, "too many timed effects");
        let mut next = self.schedule_for_change();
        ensure!(
            next.rules.is_some() || !saved.spans.is_empty(),
            "empty list of timed effects"
        );
        for (i, span) in saved.spans.iter().enumerate() {
            let rule = data
                .effect_rule(&span.id)
                .filter(|rule| self.in_wave(rule.wave))
                .context("unknown timed effect")?;
            let clearable = span.poison() || span.id == "spores";
            // A contact in the second of a treatment starts one second late,
            // and an effect that is driven out stays for one more second.
            let latest = now + u64::from(clearable);
            ensure!(
                BODY.contains(&span.part.as_str())
                    && (!rule.dosing.main_part || main_part(&span.part) == span.part)
                    && (1..=rule.max_intensity).contains(&span.intensity)
                    && span.seconds <= i32::MAX as u32
                    && (rule.max_duration == 0 || span.seconds <= rule.max_duration)
                    && span.start <= latest
                    && span
                        .cut
                        .map_or(true, |cut| (span.start..=latest + 1).contains(&cut)),
                "invalid timed effect"
            );
            // After an early removal its aftereffect is one second away.
            ensure!(
                clearable || span.gone(true) > now || rule.after.is_some() && span.cut == Some(now),
                "a timed effect outlived its time"
            );
            ensure!(
                clearable
                    || !saved.spans[..i]
                        .iter()
                        .any(|old| old.is(&span.id, &span.part) && old.gone(true) > span.start),
                "one timed effect overlaps itself"
            );
        }
        next.rows.clone_from(&saved.spans);
        next.played = true;
        ensure!(
            next.fingerprint(data)? == saved.rules,
            "changed timed effect rules"
        );
        next.compile(data);
        self.native_modifiers = Some(Arc::new(next));
        Ok(())
    }
}
