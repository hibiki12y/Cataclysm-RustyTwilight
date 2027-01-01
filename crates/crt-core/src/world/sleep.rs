//! Falling asleep, staying asleep and what wakes the survivor, as BN does it,
//! with the sleep debt and the calorie limit of traits.
//!
//! An action of sleep is one interval of world time. The survivor first tries
//! to fall asleep, one roll every half hour, and after each slice of the
//! interval [`World::sleep_step`] decides whether it goes on. All rolls come
//! from streams of their own, keyed by the second, so how the time is cut
//! never changes them.

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

use super::{suffer::stream, NativeModifier, Needs, World, MOVES_PER_TURN};
use crate::{fingerprint::Fingerprint, BodyPart, FieldKind, MonsterAttitude, Point, ThermalPart};

pub(in crate::world) mod spot;
pub use spot::Comfort;
use spot::Sleeper;
pub(in crate::world) use spot::{between, lifted, one_in};

const SECOND: u64 = MOVES_PER_TURN as u64;
/// The longest sleep that one action can ask for: BN's 24 hours, or a sunrise
/// which can lie a little further ahead.
const LONGEST: u32 = 25 * 3600 * MOVES_PER_TURN;
/// BN sleeps for at most ten hours after an attempt.
const NIGHT: u32 = 10 * 3600;
const RETRY: u64 = 30 * 60;
/// Seconds of the longest cough, imported ones included.
pub(super) const COUGH_LONGEST: u64 = 10_000_000;
const HALF_HOUR: u64 = 30 * 60;
pub(super) const DEBT_EFFECT: u32 = 2880;

/// Why a sleep or an attempt ended.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Wake {
    Rested,
    StillInDebt,
    TimeUp,
    Bright,
    Noise,
    Cold,
    Hot,
    Hurt,
    Pain,
    Danger,
    Vomit,
    Refused,
    /// An alarm clock or an internal alarm (BN `effect_alarm_clock`).
    Alarm,
}

/// Why the survivor fell asleep without wanting to. A drug has no cause.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Drowse {
    Nap,
    Exhausted,
    Collapse,
}

/// What the player can expect before trying to sleep.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Outlook {
    Never,
    Later,
    Maybe,
    Certain,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SleepReport {
    pub cause: Option<Drowse>,
    /// Sleep really began.
    pub slept: bool,
    pub ended: Option<Wake>,
}

/// Only an interactive attempt can pause for a nearby enemy. Old saves
/// and non-interactive sleeps stop at the first sign of danger.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Nearby {
    #[default]
    Stop,
    Ask,
    Ignore,
    Question,
}

impl Nearby {
    pub(super) fn watch(ignore: bool) -> Self {
        if ignore {
            Self::Ignore
        } else {
            Self::Ask
        }
    }

    fn stops(&self) -> bool {
        *self == Self::Stop
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Attempt {
    /// Elapsed moves at which the player's choice ends.
    until: u64,
    /// Ask at each half hour whether to go on.
    ask: bool,
    #[serde(default, skip_serializing_if = "Nearby::stops")]
    nearby: Nearby,
}

/// The saved state of sleep. All of it is absent until something happens.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Rest {
    /// The first elapsed second with a new roll.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    next_try: Option<u64>,
    /// An attempt that waits for the answer of the player.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    attempt: Option<Attempt>,
    /// A recent cough: recovery is halved before this elapsed second.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cough_until: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cause: Option<Drowse>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    slept: bool,
    /// Do not ask again (BN `sleep_query`). An attempt that falls asleep or
    /// is interrupted ends it; one that only runs out of time keeps it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    quiet: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ended: Option<Wake>,
}

impl Rest {
    pub(crate) fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Carry the state of an imported BN survivor.
    pub(super) fn imported(next_try: Option<u64>, cough_until: Option<u64>) -> Self {
        Self {
            next_try,
            cough_until,
            ..Self::default()
        }
    }

    pub(super) fn attempt_over(&mut self) {
        self.attempt = None;
    }

    pub(super) fn force(&mut self, cause: Drowse) {
        self.cause = Some(cause);
        self.slept = false;
        self.ended = None;
    }

    /// A forced sleep that never begins.
    pub(super) fn drop_cause(&mut self) {
        self.cause = None;
    }

    pub(super) fn cough(&mut self, second: u64) {
        let until = self.cough_until.map_or(second, |at| at.max(second));
        // The longest that a save may hold.
        self.cough_until = Some((until + 300).min(second + COUGH_LONGEST));
    }

    pub(super) fn coughed(&self, second: u64) -> bool {
        self.cough_until.is_some_and(|until| second < until)
    }
}

/// What lasts only while time passes, and what the client has not told yet.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct Live {
    /// An attempt is running now.
    pub(super) trying: bool,
    /// An activity with BN's `rest_amount` runs now.
    pub(super) resting: bool,
    /// Elapsed moves at which the sleep timer ends.
    end: u64,
    pain: u16,
    second: u64,
    noises: u32,
    pub(super) woken: bool,
    pub(super) lost_moves: u32,
    /// An alarm rang, and whether it found a sleeper.
    pub(super) rang: Option<bool>,
    /// A sleep ended before its alarm.
    pub(super) early: bool,
    /// A sleep ended after an alarm that nobody heard.
    pub(super) slept_through: bool,
    pub(super) yawned: bool,
    pub(super) drowsy: Option<u8>,
    pub(super) hungry: Option<u8>,
    /// A sleep or an attempt ended and nobody has said so.
    untold: bool,
    asked: bool,
    #[cfg(test)]
    force_single_second: bool,
}

/// News of the body since the client last asked.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BodyNews {
    /// `lack_sleep` began.
    pub yawned: bool,
    /// A sign of sleep debt: one of BN's four, from 1.
    pub drowsy: Option<u8>,
    /// A hunger warning from 1, mild, to 4, starving.
    pub hungry: Option<u8>,
    /// A sleep or an attempt ended.
    pub woke: Option<SleepReport>,
    /// The attempt has stopped to ask whether to go on.
    pub asked: bool,
    /// An alarm rang, and whether it found a sleeper.
    pub rang: Option<bool>,
    /// The survivor woke before the alarm, which is gone now.
    pub early: bool,
    /// The alarm rang unheard before the survivor woke.
    pub slept_through: bool,
}

impl World<'_> {
    /// Whether the sleep rules of BN hold here.
    pub fn sleep_rules(&self) -> bool {
        self.in_wave(super::gates::SM_SLEEP)
            && self.ailments_enabled()
            && self.environment.is_some()
    }

    pub fn take_body_news(&mut self) -> BodyNews {
        let report = self.sleep_report();
        self.needs
            .as_mut()
            .map_or_else(BodyNews::default, |n| BodyNews {
                yawned: std::mem::take(&mut n.live.yawned),
                drowsy: n.live.drowsy.take(),
                hungry: n.live.hungry.take(),
                woke: report.filter(|_| std::mem::take(&mut n.live.untold)),
                asked: std::mem::take(&mut n.live.asked),
                rang: n.live.rang.take(),
                early: std::mem::take(&mut n.live.early),
                slept_through: std::mem::take(&mut n.live.slept_through),
            })
    }

    /// An attempt waits for the answer of the player.
    pub fn sleep_question(&self) -> bool {
        self.hp > 0 && self.needs().is_some_and(|n| n.sleep.attempt.is_some())
    }

    /// The attempt paused for danger before this turn's sleep roll.
    pub fn sleep_danger(&self) -> bool {
        self.needs()
            .and_then(|n| n.sleep.attempt)
            .is_some_and(|a| a.nearby == Nearby::Question)
    }

    pub fn sleep_report(&self) -> Option<SleepReport> {
        let rest = &self.needs()?.sleep;
        (rest.cause.is_some() || rest.slept || rest.ended.is_some()).then_some(SleepReport {
            cause: rest.cause,
            slept: rest.slept,
            ended: rest.ended,
        })
    }

    /// The report of the last sleep belongs to one action. A nap that still
    /// waits or runs keeps its cause.
    pub(super) fn clear_sleep_feedback(&mut self) {
        if self.in_sleep_state() || self.passed_out() {
            return;
        }
        if let Some(n) = &mut self.needs {
            n.sleep.cause = None;
            n.sleep.slept = false;
            n.sleep.ended = None;
        }
    }

    pub(super) fn attempting(&self) -> bool {
        self.needs().is_some_and(|n| n.live.trying)
    }

    /// Trying to sleep or asleep.
    pub(super) fn in_sleep_state(&self) -> bool {
        self.needs().is_some_and(|n| n.sleeping || n.live.trying)
    }

    /// Time slices have to be single seconds when awake with severe sleep debt,
    /// or during sleep/attempt whenever a per-second rule, modifier, extreme
    /// temperature, or immediate roll could fire before the next coarse tick.
    pub(super) fn sleep_needs_single_second(&self) -> bool {
        if !self.sleep_rules() {
            return false;
        }
        let Some(n) = self.needs() else {
            return false;
        };
        #[cfg(test)]
        if n.live.force_single_second {
            return true;
        }
        if !n.sleeping && !n.live.trying {
            return n.sleep_deprivation >= DEBT_EFFECT as i32;
        }
        if self.has_active_suffer()
            || self.effect_refuses("sleep")
            || self.rots()
            || self.native_modifiers().any(|m| m.id != "lack_sleep")
        {
            return true;
        }
        #[cfg(feature = "lua")]
        if self.lua_hears_effect_tick()
            || (self.lua_hears_effect_removed() && self.native_modifiers().next().is_some())
            || self
                .lua_rpg()
                .is_some_and(|r| r.damaged_soul_until.is_some())
        {
            return true;
        }
        if !n.sleeping {
            let Some(_attempt) = n.sleep.attempt else {
                return true;
            };
            let second = self.elapsed_moves / SECOND;
            return !self.meth() && n.sleep.next_try.map_or(true, |at| second >= at);
        }
        if (n.fatigue <= 25 && !self.is_hibernating()) || self.hypothermic() {
            return true;
        }
        if !self.has_bionic("bio_sleep_shutdown")
            && !self.has_mutation("SEESLEEP")
            && self.senses_enabled()
        {
            if self.parasite_blind() || self.conjured_blindness() {
                return true;
            }
            if !self.eyes_fail() && self.sky_light_ramps_this_minute() {
                return true;
            }
        }
        if let Some(parts) = self.exposure().and_then(|e| e.parts.as_ref()) {
            let low = 2000 - n.fatigue / 2;
            let high = 8000 + n.fatigue / 2;
            if parts.iter().any(|p| {
                let t = 5 * i32::from(p.centi_c) - 13500;
                t < low || t > high
            }) {
                return true;
            }
        }
        false
    }

    /// Cap a coalesced sleep/attempt slice at the next exact wake, retry,
    /// half-hour prompt, timer end, or deterministic light-wake second.
    pub(super) fn until_sleep_event(&self, moves: u32) -> u32 {
        if !self.sleep_rules() || self.sleep_needs_single_second() {
            return moves;
        }
        let Some(n) = self.needs() else {
            return moves;
        };
        if !n.sleeping && !n.live.trying {
            return moves;
        }
        let mut limit = moves;
        if !n.sleeping {
            let Some(attempt) = n.sleep.attempt else {
                return limit;
            };
            let until = attempt.until.saturating_sub(self.elapsed_moves).max(1);
            limit = u64::from(limit).min(until) as u32;
            if !self.meth() {
                if let Some(next_try) = n.sleep.next_try {
                    let target = next_try.saturating_mul(SECOND);
                    if target > self.elapsed_moves {
                        limit = u64::from(limit).min(target - self.elapsed_moves) as u32;
                    }
                }
            }
            if attempt.ask {
                let epoch = self.effect_epoch();
                let cal = epoch + self.elapsed_moves / SECOND;
                let next_half = (cal / HALF_HOUR + 1) * HALF_HOUR;
                let target = next_half.saturating_sub(epoch).saturating_mul(SECOND);
                if target > self.elapsed_moves {
                    limit = u64::from(limit).min(target - self.elapsed_moves) as u32;
                }
            }
            return limit;
        }
        let until_end = n.live.end.saturating_sub(self.elapsed_moves).max(1);
        limit = u64::from(limit).min(until_end) as u32;
        let shut = self.has_bionic("bio_sleep_shutdown");
        let seesleep = self.has_mutation("SEESLEEP");
        let dark_proof = shut || seesleep || !self.senses_enabled() || self.eyes_fail();
        if !dark_proof {
            let light = i32::from(self.light_at(self.player));
            // `spot::light_wakes` rolls `between(5, 200) + between(0, fatigue * 10) >= 5`,
            // so `light <= 5` can never wake regardless of RNG.
            if light > 5 {
                let seed = self.environment.as_ref().expect("climate").seed;
                let heavy = self.has_mutation("HEAVYSLEEPER2");
                // `until_environment_tick` caps at 60s boundaries, so scan at most one minute.
                let minute = 60 * SECOND;
                let cap = u64::from(limit).min(minute - self.elapsed_moves % minute);
                let start_sec = self.elapsed_moves / SECOND;
                let end_sec = (self.elapsed_moves + cap) / SECOND;
                for sec in (start_sec + 1)..=end_sec {
                    let mut rolls = stream(seed, "sleep_light", sec);
                    if spot::light_wakes(light, n.fatigue, heavy, &mut rolls) {
                        let target = sec * SECOND;
                        if target > self.elapsed_moves {
                            limit = u64::from(limit).min(target - self.elapsed_moves) as u32;
                        }
                        break;
                    }
                }
            }
        }
        limit
    }

    /// An active effect that blocks or removes another keeps it away.
    pub(super) fn effect_refuses(&self, id: &str) -> bool {
        let data = self.map.catalog();
        self.native_modifiers().any(|effect| {
            data.effect_rule(effect.id)
                .is_some_and(|rule| rule.dosing.refuses(id))
        })
    }

    /// The calorie limit: BN takes the lowest negative and the highest
    /// positive scale of the mutations, not their sum.
    pub(super) fn kcal_capacity(&self) -> i32 {
        if !self.in_wave(super::gates::SM_SLEEP) {
            return super::needs::CAPACITY;
        }
        capacity(self.mutations().map(|m| m.traits.values.kcal_scale))
    }

    /// Apply a new limit at once. BN cuts the reserve at its next change.
    pub(in crate::world) fn resize_reserve(&mut self) {
        if !self.in_wave(super::gates::SM_SLEEP) || self.needs.is_none() {
            return;
        }
        let limit = self.kcal_capacity();
        self.needs.as_mut().expect("needs").resize(limit);
    }

    /// The limit and the sleep state of an imported survivor. An older
    /// import keeps the fixed limit.
    /// The reserve is set again: the inborn traits alone, which come before
    /// the gained ones, may have cut it.
    pub(super) fn settle_imported_sleep(
        &mut self,
        stored: i32,
        next_try: Option<u64>,
        cough: Option<u64>,
    ) {
        if self.in_wave(super::gates::SM_SLEEP) {
            if let Some(n) = &mut self.needs {
                n.sleep = Rest::imported(next_try, cough);
                n.stored_kcal = stored;
            }
            self.resize_reserve();
        } else if let Some(n) = &mut self.needs {
            n.resize(super::needs::CAPACITY);
        }
    }

    /// Check what a save holds against the world that restores it.
    pub(super) fn check_sleep_state(&self) -> Result<()> {
        let Some(n) = self.needs() else {
            return Ok(());
        };
        ensure!(
            n.healthy_kcal == self.kcal_capacity(),
            "invalid calorie limit"
        );
        if n.death == Some(super::NeedDeath::Sepsis) {
            ensure!(
                self.injuries
                    .as_ref()
                    .is_some_and(super::Injuries::sepsis_fatal),
                "invalid cause of death"
            );
        }
        let rest = &n.sleep;
        if !self.in_wave(super::gates::SM_SLEEP) {
            ensure!(
                rest.is_empty() && n.sleep_data.is_none(),
                "sleep state from a newer rule"
            );
            return Ok(());
        }
        ensure!(
            n.sleep_data
                .map_or(true, |saved| saved == self.sleep_data()),
            "changed sleep data"
        );
        let second = self.elapsed_moves / SECOND;
        ensure!(
            rest.next_try.map_or(true, |at| at <= second + RETRY)
                && rest
                    .cough_until
                    .map_or(true, |at| at <= second + COUGH_LONGEST)
                && rest.attempt.map_or(true, |a| {
                    (a.nearby.stops() || self.in_wave(super::gates::WORK_ASKS))
                        && a.until > self.elapsed_moves
                        && a.until - self.elapsed_moves <= u64::from(LONGEST)
                        && self.hp > 0
                        && !self.is_riding()
                        && !self.passed_out()
                })
                // A refused sleep keeps its cause for the report.
                && (rest.cause.is_none()
                    || rest.slept
                    || rest.ended.is_some()
                    || self.passed_out()),
            "invalid sleep state"
        );
        Ok(())
    }

    /// A fingerprint of the data that only the sleep rules read.
    pub(super) fn sleep_data(&self) -> u64 {
        let data = self.map.catalog();
        let mutations: Vec<_> = data
            .mutations()
            .filter_map(|m| {
                let v = &m.traits.values;
                (v.kcal_scale != 0. || v.fatigue_regen_modifier != 0. || v.bodytemp_sleep != 0)
                    .then_some((
                        &m.id,
                        v.kcal_scale.to_bits(),
                        v.fatigue_regen_modifier.to_bits(),
                        v.bodytemp_sleep,
                    ))
            })
            .collect();
        let furniture: Vec<_> = data
            .furniture_rest()
            .filter(|&(_, comfort, warmth)| comfort != 0 || warmth != 0)
            .collect();
        let traps: Vec<_> = data
            .traps()
            .filter(|t| t.comfort != 0 || t.bedding_warmth != 0)
            .map(|t| (&t.id, t.comfort, t.bedding_warmth))
            .collect();
        // A small test catalog has no recipes and so no sleeping aid.
        let aids = data
            .recipe_catalog()
            .ok()
            .map_or_else(Vec::new, |r| r.with_quality("SLEEP_AID").collect());
        let mut hash = Fingerprint::new();
        serde_json::to_writer(
            &mut hash,
            &(mutations, data.deprivation_rule(), furniture, traps, aids),
        )
        .expect("plain data");
        hash.finish()
    }

    /// The raw comfort of the square, BN `base_comfort_value`.
    fn comfort_sum(&self) -> i32 {
        let Some(cell) = self.map.at(self.player) else {
            return 0;
        };
        let here = self.player;
        let web = self.field_at(here, FieldKind::Web);
        let furniture = cell.furniture;
        let terrain = cell.terrain.id.as_str();
        // BN takes the best of an item and what it holds.
        let bedding = self.in_wave(super::gates::VEH_BEDDING);
        let aid = |id: u64, kind: crate::Item| {
            let data = self.map.catalog();
            let quality = |item| {
                let level = data
                    .definition_for_item(item)
                    .and_then(|d| data.recipe_catalog().ok()?.quality(&d.id, "SLEEP_AID"))
                    .map(i32::from);
                if bedding {
                    level.filter(|&q| q >= 0)
                } else {
                    // Older games gave every ordinary item quality zero.
                    Some(level.unwrap_or(0))
                }
            };
            self.nested(id)
                .filter_map(|held| quality(held.kind))
                .chain(quality(kind))
                .max()
        };
        if self.has_mutation("CHLOROMORPH") {
            let plant = if furniture.is_some() || self.vehicle_at(here).is_some() {
                -999
            } else {
                match terrain {
                    "t_dirt" | "t_pit" | "t_dirtmound" | "t_pit_shallow" => 10,
                    "t_grass" => 5,
                    _ => -999,
                }
            };
            return plant;
        }
        if self.has_mutation("THRESH_SPIDER")
            && (self.has_mutation("WEB_SPINNER") || self.has_mutation("WEB_WEAVER"))
        {
            return if web >= 3 { 10 } else { -999 };
        }
        let walk = i32::from(cell.move_cost().unwrap_or(0));
        let mut used_cargo_aid = false;
        let mut sum = if self.mutation_powered("SHELL2") {
            4
        } else if let Some(bed) = self.vehicle_bed() {
            let mut comfort = bed.comfort;
            for item in bed.items().filter_map(|id| self.cargo_item(id)) {
                if let Some(quality) = aid(item.id, item.kind) {
                    used_cargo_aid = true;
                    comfort = comfort.saturating_add(quality);
                }
            }
            comfort
        } else if let Some(f) = furniture {
            i32::from(f.comfort)
        } else if self.has_mutation("WEB_WALKER") && web >= 3 {
            4
        } else if terrain == "t_improvised_shelter" {
            3
        } else if matches!(
            terrain,
            "t_floor"
                | "t_floor_waxed"
                | "t_carpet_red"
                | "t_carpet_yellow"
                | "t_carpet_green"
                | "t_carpet_purple"
        ) {
            1
        } else if let Some((comfort, _)) = self.resting_trap() {
            i32::from(comfort)
        } else {
            -walk
        };
        // A pillow on the ground can help only if the hold supplied no aid.
        if !used_cargo_aid && !self.items_at(here).is_empty() {
            sum = sum.saturating_add(
                self.instances()
                    .filter(|item| item.position == Some(here))
                    .filter_map(|item| aid(item.id, item.kind))
                    .fold(0_i32, i32::saturating_add),
            );
        }
        let mut bare = true;
        for id in self.worn_armor_ids() {
            let Some(item) = self.instance(id).map(|i| i.kind) else {
                continue;
            };
            sum = sum.saturating_add(aid(id, item).unwrap_or(0));
            bare &= self
                .item_definition(item)
                .is_some_and(|d| d.flags.contains("SKINTIGHT") || d.flags.contains("OVERSIZE"));
        }
        sum = sum.saturating_add(i32::from(bare));
        let wielded = self.weapon_instance().and_then(|id| self.instance(id));
        sum =
            sum.saturating_add(wielded.map_or(0, |item| 2 * aid(item.id, item.kind).unwrap_or(0)));
        let fungal = self.has_mutation("M_SKIN3") && self.on_fungus();
        let water = self.has_mutation("WATERSLEEP") && cell.terrain.flags.contains("SWIMMABLE");
        if fungal || water {
            sum = sum.saturating_add(10);
        }
        sum
    }

    pub(super) fn on_fungus(&self) -> bool {
        self.map.at(self.player).is_some_and(|cell| {
            cell.terrain.flags.contains("FUNGUS")
                || cell.furniture.is_some_and(|f| f.flags.contains("FUNGUS"))
        })
    }

    pub fn sleep_comfort(&self) -> Comfort {
        Comfort::of(self.comfort_sum())
    }

    fn readiness(&self) -> i32 {
        let n = self.needs().expect("needs");
        let water = self
            .map
            .at(self.player)
            .is_some_and(|c| c.terrain.flags.contains("SWIMMABLE"));
        let mut extra = 0;
        if self.has_mutation("INSOMNIA") {
            extra -= 12;
        }
        if self.has_mutation("EASYSLEEPER") {
            extra += 40;
        }
        if self.has_mutation("EASYSLEEPER2") {
            extra += 100;
        }
        if self.bionic_active("bio_soporific") {
            extra += 30;
        }
        if self.has_mutation("WATERSLEEP") && water {
            extra += 10;
        }
        spot::readiness(
            self.sleep_comfort(),
            &Sleeper {
                fatigue: n.fatigue,
                stimulant: n.stimulant,
                insomnia: self.has_mutation("INSOMNIA"),
                extra,
            },
        )
    }

    pub fn sleep_outlook(&self) -> Outlook {
        if !self.sleep_rules() || self.needs.is_none() {
            return Outlook::Maybe;
        }
        let s = self.readiness();
        let n = self.needs().expect("needs");
        if self.meth() || self.effect_refuses("sleep") || s <= -8 {
            Outlook::Never
        } else if n
            .sleep
            .next_try
            .is_some_and(|at| self.elapsed_moves / SECOND < at)
        {
            Outlook::Later
        } else if s > 8 {
            Outlook::Certain
        } else {
            Outlook::Maybe
        }
    }

    pub(super) fn meth(&self) -> bool {
        self.native_modifier_active_at("meth", self.elapsed_moves / SECOND)
    }

    /// Penalties of sleep debt. They follow from the debt alone, as the
    /// relief of a painkiller follows from its value.
    pub fn deprivation(&self) -> Option<NativeModifier<'_>> {
        let debt = self
            .needs()
            .filter(|_| self.in_wave(super::gates::SM_SLEEP))?
            .sleep_deprivation;
        if debt < DEBT_EFFECT as i32 || self.effect_refuses("sleep_deprived") {
            return None;
        }
        let (id, rule) = self.map.catalog().deprivation_rule()?;
        let level = ((debt / 480 + 1) as u16).min(rule.max_intensity);
        let reduced = self.meth();
        let [strength, dexterity, perception, intelligence, speed] = rule.values(level, reduced);
        Some(NativeModifier {
            id,
            part: super::ailments::WHOLE_BODY,
            remaining_moves: 0,
            intensity: level,
            resisted: reduced,
            strength,
            dexterity,
            perception,
            intelligence,
            speed,
        })
    }

    fn set_attempt(&mut self, moves: u32, nearby: Nearby) {
        let until = self.elapsed_moves + u64::from(moves);
        let n = self.needs.as_mut().expect("needs");
        let ask = !n.sleep.quiet;
        n.sleep.attempt = Some(Attempt { until, ask, nearby });
        n.sleep.cause = None;
        n.sleep.slept = false;
        n.sleep.ended = None;
    }

    /// The player's sleep of at most `moves`.
    pub(super) fn try_sleep(&mut self, moves: u32, nearby: Nearby) -> Result<()> {
        ensure!(moves <= LONGEST, "cannot sleep that long");
        self.brush_web_aside();
        self.set_attempt(moves, nearby);
        self.run_attempt(false)
    }

    /// Answer the question: go on, and ask again or not.
    pub fn keep_trying(&mut self, ask: bool) -> Result<()> {
        ensure!(
            self.sleep_question() && !self.sleep_danger(),
            "no retry waits"
        );
        let n = self.needs.as_mut().expect("needs");
        n.sleep.attempt.as_mut().expect("asked").ask = ask;
        n.sleep.quiet = !ask;
        self.run_attempt(false)
    }

    /// Continue this same attempt, preserving the deadline and retry choice.
    pub fn continue_past_danger(&mut self, ignore: bool) -> Result<()> {
        ensure!(self.sleep_danger(), "no sleep warning waits");
        let n = self.needs.as_mut().expect("needs");
        n.sleep.attempt.as_mut().expect("asked").nearby = Nearby::watch(ignore);
        self.run_attempt(true)
    }

    /// Get up.
    pub fn stop_trying(&mut self) -> Result<()> {
        ensure!(self.sleep_question(), "no attempt to sleep waits");
        if self.sleep_danger() {
            self.needs.as_mut().expect("needs").sleep.quiet = false;
            self.end_sleep(Wake::Danger);
        } else {
            self.needs.as_mut().expect("needs").sleep.attempt = None;
        }
        Ok(())
    }

    /// BN brushes a thin web aside before the attempt, unless the survivor
    /// sleeps in webs.
    fn brush_web_aside(&mut self) {
        let spider = self.has_mutation("THRESH_SPIDER")
            && (self.has_mutation("WEB_SPINNER") || self.has_mutation("WEB_WEAVER"));
        if self.has_mutation("WEB_WALKER")
            && !spider
            && (1..3).contains(&self.field_at(self.player, FieldKind::Web))
        {
            self.clear_web();
        }
    }

    fn run_attempt(&mut self, resume_roll: bool) -> Result<()> {
        let attempt = self.needs().and_then(|n| n.sleep.attempt).expect("attempt");
        let moves = u32::try_from(attempt.until.saturating_sub(self.elapsed_moves))?;
        self.running = false;
        self.reset_aim();
        let pain = self.perceived_pain();
        let live = &mut self.needs.as_mut().expect("needs").live;
        live.pain = pain;
        live.trying = true;
        live.woken = false;
        // A warning precedes the roll and the half-hour question. Finish
        // that turn once before checking for a new threat next turn.
        let result =
            if resume_roll && self.roll_for_sleep(attempt, self.elapsed_moves % SECOND == 0) {
                Ok(())
            } else {
                self.advance_time(moves)
            };
        let over = self.hp == 0 || self.elapsed_moves >= attempt.until;
        let passed_out = self.passed_out();
        let n = self.needs.as_mut().expect("needs");
        let slept = std::mem::take(&mut n.sleeping);
        n.live.trying = false;
        if slept || over || passed_out {
            n.sleep.attempt = None;
        }
        if slept && !over && n.sleep.ended.is_none() {
            n.sleep.ended = Some(Wake::Vomit);
        }
        if result.is_ok() && over && n.sleep.ended.is_none() {
            n.sleep.ended = Some(Wake::TimeUp);
            n.live.untold = true;
        }
        if slept && !over {
            n.live.untold = true;
        }
        self.observe();
        result
    }

    /// Sleep that nobody chose, or a pulse of a drug: no attempt and no roll.
    pub(super) fn sleep_for(&mut self, seconds: u32) -> Result<()> {
        if self.effect_refuses("sleep") {
            self.needs.as_mut().expect("needs").sleep.ended = Some(Wake::Refused);
            return Ok(());
        }
        // An effect of N seconds ends in the second N - 1 after its start.
        let moves = seconds.saturating_sub(1).max(1) * MOVES_PER_TURN;
        let pain = self.perceived_pain();
        let end = self.elapsed_moves + u64::from(moves);
        let n = self.needs.as_mut().expect("needs");
        n.sleeping = true;
        n.sleep.slept = true;
        n.sleep.ended = None;
        n.sleep.attempt = None;
        n.live.end = end;
        n.live.pain = pain;
        n.live.woken = false;
        self.running = false;
        self.reset_aim();
        let result = if self.wakes_at_once() {
            Ok(())
        } else {
            self.advance_time(moves)
        };
        let over = self.elapsed_moves >= end;
        let n = self.needs.as_mut().expect("needs");
        n.sleeping = false;
        if n.sleep.ended.is_none() {
            n.sleep.ended = Some(if over { Wake::TimeUp } else { Wake::Vomit });
        }
        n.live.untold = true;
        self.observe();
        result
    }

    fn end_sleep(&mut self, why: Wake) {
        let n = self.needs.as_mut().expect("needs");
        n.sleep.ended = Some(why);
        n.sleep.attempt = None;
        n.live.woken = true;
        n.live.untold = true;
        if why != Wake::Alarm && n.sleep.slept {
            self.drop_alarm_on_waking();
        }
        #[cfg(feature = "lua")]
        self.lua_on_wake_up();
    }

    /// Wake the survivor, for an alarm and for other packages.
    pub fn wake(&mut self, why: Wake) {
        if self.in_sleep_state() {
            self.end_sleep(why);
        }
    }

    pub(super) fn enemy_within(&self, range: u16) -> bool {
        let near = |p: Point| {
            p.x.abs_diff(self.player.x).max(p.y.abs_diff(self.player.y)) <= range && self.can_see(p)
        };
        self.npcs()
            .any(|n| n.alive() && n.hostile && n.zone == self.active_zone() && near(n.position))
            || self
                .zombies
                .iter()
                .any(|m| self.monster_attitude(m) == MonsterAttitude::Attack && near(m.position))
    }

    fn sleep_pain_bonus(&self) -> (i32, i32) {
        if self.has_bionic("bio_sleep_shutdown") {
            (1000, 1000)
        } else if self.has_mutation("HEAVYSLEEPER2") {
            (5, 50)
        } else if self.has_mutation("HEAVYSLEEPER") {
            (2, 30)
        } else {
            (0, 0)
        }
    }

    /// Run after each slice of an interval. True ends the interval.
    pub(super) fn sleep_step(&mut self) -> bool {
        let Some(n) = self.needs() else {
            return false;
        };
        if !n.live.trying && !n.sleeping {
            return false;
        }
        if self.hp == 0 || n.live.woken {
            return true;
        }
        let whole = self.elapsed_moves % SECOND == 0;
        if !n.sleeping {
            return self.attempt_step(whole);
        }
        if let Some(why) = self.wake_reason(whole, false) {
            self.end_sleep(why);
            return true;
        }
        if self.elapsed_moves >= self.needs().expect("needs").live.end {
            self.end_sleep(Wake::TimeUp);
            return true;
        }
        false
    }

    fn attempt_step(&mut self, whole: bool) -> bool {
        let n = self.needs().expect("needs");
        let Some(attempt) = n.sleep.attempt else {
            return true;
        };
        let pain = self.perceived_pain();
        let why = if self.damage_taken > 0 || self.last_mount_fall().is_some() {
            Some(Wake::Hurt)
        } else if pain >= n.live.pain.saturating_add(2) {
            Some(Wake::Pain)
        } else if attempt.nearby != Nearby::Ignore && self.enemy_within(5) {
            if attempt.nearby == Nearby::Ask && self.elapsed_moves < attempt.until {
                let n = self.needs.as_mut().expect("needs");
                n.sleep.attempt.as_mut().expect("attempt").nearby = Nearby::Question;
                return true;
            }
            Some(Wake::Danger)
        } else {
            None
        };
        if let Some(why) = why {
            // BN cancels the activity, which forgets the answer.
            self.needs.as_mut().expect("needs").sleep.quiet = false;
            self.end_sleep(why);
            return true;
        }
        self.roll_for_sleep(attempt, whole)
    }

    fn roll_for_sleep(&mut self, attempt: Attempt, whole: bool) -> bool {
        let second = self.elapsed_moves / SECOND;
        let n = self.needs().expect("needs");
        if whole && !self.meth() && n.sleep.next_try.map_or(true, |at| second >= at) {
            let seed = self.environment.as_ref().expect("climate").seed;
            let roll = between(&mut stream(seed, "sleep_try", second), -8, 8);
            let asleep = self.readiness() + roll > 0;
            let refused = self.effect_refuses("sleep");
            let n = self.needs.as_mut().expect("needs");
            n.sleep.next_try = Some(second + RETRY);
            // BN forgets the answer when the roll succeeds, also when an
            // effect then refuses the sleep.
            n.sleep.quiet &= !asleep;
            if asleep && refused {
                self.end_sleep(Wake::Refused);
                return true;
            }
            if asleep {
                let night = self.elapsed_moves + u64::from(NIGHT - 1) * SECOND;
                n.sleeping = true;
                n.sleep.slept = true;
                n.sleep.attempt = None;
                n.live.end = night.min(attempt.until);
                return self.wakes_at_once();
            }
        }
        // The deadline comes before the question, so no save holds an
        // attempt without time left.
        let calendar = self.effect_epoch() + second;
        let ask =
            attempt.ask && whole && calendar % HALF_HOUR == 0 && self.elapsed_moves < attempt.until;
        if ask {
            self.needs.as_mut().expect("needs").live.asked = true;
        }
        ask
    }

    /// BN processes a new effect once when it adds it, and the turn does it
    /// again: the wake rules run twice in the second in which sleep begins.
    /// True when that ends the sleep.
    fn wakes_at_once(&mut self) -> bool {
        let why = self.wake_reason(true, true);
        if let Some(why) = why {
            self.end_sleep(why);
        }
        why.is_some()
    }

    /// `start` is the second in which the sleep begins: a hit from before it
    /// does not count.
    fn wake_reason(&mut self, whole: bool, start: bool) -> Option<Wake> {
        let n = self.needs().expect("needs");
        let fatigue = n.fatigue;
        let debt = n.sleep_deprivation;
        let narcosis = self.native_modifier_active_at("narcosis", self.elapsed_moves / SECOND);
        if narcosis {
            return None;
        }
        if fatigue <= 25 && !self.is_hibernating() {
            self.maybe_dream();
            self.needs.as_mut().expect("needs").fatigue = 0;
            return Some(if debt < DEBT_EFFECT as i32 {
                Wake::Rested
            } else {
                Wake::StillInDebt
            });
        }
        if self.effect_refuses("sleep") {
            return Some(Wake::Refused);
        }
        let (pain_bonus, _) = self.sleep_pain_bonus();
        let shut = self.has_bionic("bio_sleep_shutdown");
        let second = self.elapsed_moves / SECOND;
        let seed = self.environment.as_ref().expect("climate").seed;
        let n = self.needs().expect("needs");
        let rise = i32::from(self.perceived_pain().saturating_sub(n.live.pain));
        let pain = self.perceived_pain();
        self.needs.as_mut().expect("needs").live.pain = pain;
        if self.damage_taken > 0 && !shut && !start {
            return Some(Wake::Hurt);
        }
        if rise > 0 {
            let roll = between(&mut stream(seed, "sleep_pain", second), 3, 5);
            if rise >= (roll + pain_bonus).max(1) {
                return Some(Wake::Pain);
            }
        }
        if self.hypothermic() {
            return Some(Wake::Cold);
        }
        if !whole {
            return None;
        }
        let passes = if start { 2 } else { 1 };
        let seesleep = self.has_mutation("SEESLEEP");
        if seesleep && self.enemy_within(5) {
            return Some(Wake::Danger);
        }
        let dark_proof = shut || seesleep || !self.senses_enabled() || self.eyes_fail();
        let mut light = stream(seed, "sleep_light", second);
        let mut warmth = stream(seed, "sleep_warmth", second);
        for _ in 0..passes {
            if !dark_proof
                && spot::light_wakes(
                    i32::from(self.light_at(self.player)),
                    fatigue,
                    self.has_mutation("HEAVYSLEEPER2"),
                    &mut light,
                )
            {
                return Some(Wake::Bright);
            }
            let temperatures: Vec<i32> = self
                .exposure()
                .and_then(|e| e.parts.as_ref())
                .map(|parts| parts.iter().map(|p| i32::from(p.centi_c)).collect())
                .unwrap_or_default();
            for centi in temperatures {
                match spot::warmth_wakes(centi, fatigue, &mut warmth) {
                    Some(spot::Discomfort::Cold) => return Some(Wake::Cold),
                    Some(spot::Discomfort::Hot) => return Some(Wake::Hot),
                    None => {}
                }
            }
        }
        None
    }

    /// Cold enough to wake without a roll: the torso, or a limb while there
    /// is frostbite anywhere.
    fn hypothermic(&self) -> bool {
        if self.has_bionic("bio_sleep_shutdown") {
            return false;
        }
        let Some(parts) = self.exposure().and_then(|e| e.parts.as_ref()) else {
            return false;
        };
        let bitten = parts.iter().any(|p| p.frostbite() > 0 || p.recovering);
        parts.iter().any(|p| {
            if p.part == ThermalPart::Torso {
                p.centi_c <= 3400
            } else {
                bitten && p.centi_c <= 3100
            }
        })
    }

    /// Judge one noise for a sleeper, when it happens. `volume` is what
    /// reaches the square of the survivor.
    pub(super) fn noise_at_bed(&mut self, volume: u8, at: u64) {
        if volume == 0
            || !self.sleep_rules()
            || !self.needs().is_some_and(|n| n.sleeping)
            || self.deafened()
        {
            return;
        }
        let second = at / SECOND;
        let n = self.needs.as_mut().expect("needs");
        if n.live.second != second {
            n.live.second = second;
            n.live.noises = 0;
        }
        n.live.noises += 1;
        let index = n.live.noises;
        let environment = self.environment.as_ref().expect("climate");
        let seed = environment.seed;
        let weather = environment.current.as_ref();
        let attenuation = weather.map_or(0, |w| i32::from(w.sound_attenuation));
        let outdoors = !self.sheltered(self.player);
        // CRT has already taken the weather off the source, so compare on
        // the same scale.
        let ambient = if self.map.elevation() < 0 {
            25 - attenuation
        } else if outdoors {
            let wind = weather.map_or(0., |w| f64::from(w.wind_kmh) / 3.6);
            35 + ((2.24 * wind).round() as i32).min(150)
        } else {
            35 + attenuation
        };
        let (_, resist) = self.sleep_pain_bonus();
        let mut rolls = stream(seed, "sleep_noise", second);
        for _ in 1..index {
            rolls.next();
        }
        if spot::noise_wakes(i32::from(volume), ambient, resist, &mut rolls) {
            self.end_sleep(Wake::Noise);
        }
    }

    /// The warmth of the bed in BN's units of 2 mC.
    fn bed_warmth(&self) -> i32 {
        let Some(cell) = self.map.at(self.player) else {
            return 0;
        };
        let bed = self.vehicle_bed();
        let bedding = if let Some(f) = cell.furniture {
            f.bedding_warmth
        } else if let Some((_, warmth)) = self.resting_trap() {
            warmth
        } else if let Some(warmth) = bed.as_ref().and_then(|bed| bed.warmth) {
            warmth
        } else if cell.terrain.id == "t_improvised_shelter" {
            -500
        } else {
            -2000
        };
        let warmth = |item, id: Option<u64>| {
            let def = self.item_definition(item)?;
            let stats = self.armor_stats(item)?;
            let covers = [BodyPart::Torso, BodyPart::LegL, BodyPart::LegR]
                .into_iter()
                .any(|part| stats.covers_on(part, None));
            if !covers || def.volume_ml <= 250 {
                return None;
            }
            let insulation = id.map_or(def.warmth, |id| self.garment_warmth(id, def));
            Some(60 * i64::from(insulation) * def.volume_ml / 2500)
        };
        // BN floor_item_warmth never reaches through a chassis to the ground.
        let items: i64 = if let Some(bed) = bed.filter(|_| self.in_wave(super::gates::VEH_BEDDING))
        {
            bed.items()
                .filter_map(|id| warmth(self.cargo_item(id)?.kind, Some(id)))
                .sum()
        } else {
            self.items_at(self.player)
                .iter()
                .filter_map(|&(item, count)| Some(warmth(item, None)? * i64::from(count)))
                .sum::<i64>()
                + self.bedding_mod_warmth(self.player)
        };
        let fur: i32 = self
            .mutations()
            .map(|m| m.traits.values.bodytemp_sleep)
            .sum();
        let bedding = if fur >= 200 && !self.has_mutation("DOWN") {
            bedding.max(0)
        } else {
            bedding
        };
        (items.clamp(-1_000_000_000, 1_000_000_000) as i32)
            .saturating_add(bedding)
            .saturating_add(fur)
    }

    /// The bonus of the bed in hundredths of a degree, while trying or asleep.
    pub(super) fn bed_bonus(&self) -> Option<i32> {
        if !self.sleep_rules() || !self.in_sleep_state() {
            return None;
        }
        Some(self.bed_warmth() / 5)
    }
}

/// BN `max_stored_kcal` over the scales of all mutations.
pub(super) fn capacity(scales: impl Iterator<Item = f32>) -> i32 {
    let (low, high) = scales.fold((0f32, 0f32), |(low, high), s| (low.min(s), high.max(s)));
    (super::needs::CAPACITY as f32 * (1.0 + (low + high))) as i32
}

impl Needs {
    pub(super) fn resize(&mut self, limit: i32) {
        self.healthy_kcal = limit;
        self.stored_kcal = self.stored_kcal.min(limit);
        self.hunger = self.deficit();
    }
}

#[cfg(test)]
mod vehicle_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Calendar, Catalog, MapSpec, Survivor};
    use std::path::Path;

    pub(super) fn catalog() -> Catalog {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    }

    /// A survivor with needs and no climate yet.
    fn lying<'a>(data: &'a Catalog, traits: &[&str]) -> World<'a> {
        let spec: MapSpec =
            serde_json::from_value(serde_json::json!({"rows":["..."],"fill_ter":"t_floor"}))
                .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.enable_wave(crate::Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        if !traits.is_empty() {
            w.enable_mutations(traits).unwrap();
        }
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        w.enable_disease_progression().unwrap();
        w.enable_parasites().unwrap();
        w
    }

    /// BN runs the wake rules in the very second in which sleep begins: a
    /// rested survivor who passes out is awake again with no time spent.
    #[test]
    fn the_wake_rules_run_when_sleep_begins() {
        let data = catalog();
        let mut w = lying(&data, &[]);
        w.enable_environment(Calendar::new(0, 0, 14).unwrap(), 42)
            .unwrap();
        w.sleep_for(30).unwrap();
        let report = w.sleep_report().unwrap();
        assert_eq!((report.slept, report.ended), (true, Some(Wake::Rested)));
        assert_eq!(w.elapsed_moves(), 0);
    }

    /// A sleeping aid counts as BN's item quality does, from inside another
    /// item too. The test lays a bag on the square and puts a pillow in it.
    #[test]
    fn a_sleeping_aid_counts_from_inside_a_bag() {
        let data = catalog();
        let mut w = lying(&data, &[]);
        let kind = |id: &str| data.item_kind(id).unwrap();
        w.place_ground_stack(w.player, kind("bag_canvas"), 1)
            .unwrap();
        let bag = w.instances().next().unwrap().id;
        let pillow = w.give_starting_item(kind("pillow")).unwrap();
        let before = w.comfort_sum();
        w.put_in(pillow, bag).unwrap();
        assert_eq!(w.comfort_sum(), before + 2);
    }

    fn asleep<'a>(data: &'a Catalog, traits: &[&str]) -> World<'a> {
        let mut w = lying(data, traits);
        w.enable_environment(Calendar::new(0, 0, 14).unwrap(), 42)
            .unwrap();
        w.needs.as_mut().unwrap().sleeping = true;
        w
    }

    /// A noise is judged when it happens. Far above the ambient noise it
    /// wakes; a deaf sleeper and one who is awake ignore it. The test calls
    /// the rule with the volume that reaches the bed.
    #[test]
    fn a_loud_noise_wakes_unless_deaf() {
        let data = catalog();
        let woken = |traits: &[&str], volume| {
            let mut w = asleep(&data, traits);
            w.noise_at_bed(volume, 100);
            w.needs().unwrap().sleep.ended
        };
        assert_eq!(woken(&[], 120), Some(Wake::Noise));
        assert_eq!(woken(&[], 5), None);
        assert_eq!(woken(&["DEAF"], 120), None);
        // A heavy sleeper is harder to wake, never impossible.
        let hits = |traits: &[&str]| {
            (0..400u64)
                .filter(|&second| {
                    let mut w = asleep(&data, traits);
                    w.noise_at_bed(45, second * SECOND);
                    w.needs().unwrap().sleep.ended.is_some()
                })
                .count()
        };
        assert!(hits(&["HEAVYSLEEPER"]) < hits(&[]));
    }

    /// Pain wakes when it rises by 3 to 5 at once: the test raises the
    /// perceived pain of a sleeper and asks for the reason to wake.
    #[test]
    fn a_sudden_pain_wakes() {
        let data = catalog();
        for (rise, woken) in [(2, None), (6, Some(Wake::Pain))] {
            let mut w = asleep(&data, &[]);
            w.needs.as_mut().unwrap().fatigue = 300;
            w.spell_pain(-rise);
            assert_eq!(w.wake_reason(false, false), woken, "{rise}");
        }
    }

    /// The lit lamp wakes a rested sleeper within minutes, the dark night
    /// does not. The test asks for the reason to wake in each of 3000 seconds.
    #[test]
    fn a_lit_lamp_wakes() {
        let data = catalog();
        let woken = |lamp| {
            let mut w = lying(&data, &[]);
            w.enable_senses(Calendar::new(0, 0, 14).unwrap()).unwrap();
            w.enable_environment(Calendar::new(0, 0, 14).unwrap(), 42)
                .unwrap();
            if lamp {
                w.toggle_light().unwrap();
            }
            w.needs.as_mut().unwrap().sleeping = true;
            w.needs.as_mut().unwrap().fatigue = 30;
            (1..3000u64).any(|second| {
                w.elapsed_moves = second * SECOND;
                w.wake_reason(true, false) == Some(Wake::Bright)
            })
        };
        assert!(woken(true));
        assert!(!woken(false));
    }

    /// Two coughs halve the recovery for ten minutes. BN recovers 2 each five
    /// minutes, so 15 minutes of sleep give 5 instead of 6.
    #[test]
    fn a_cough_halves_the_recovery() {
        let data = catalog();
        for (coughs, fatigue) in [(0, 294), (2, 295)] {
            let mut w = lying(&data, &[]);
            w.enable_environment(Calendar::new(0, 0, 14).unwrap(), 42)
                .unwrap();
            let n = w.needs.as_mut().unwrap();
            n.fatigue = 300;
            for _ in 0..coughs {
                n.sleep.cough(0);
            }
            w.sleep_for(901).unwrap();
            assert_eq!(w.needs().unwrap().fatigue, fatigue, "{coughs}");
        }
    }

    /// The warmth of the floor in BN's units, and the bonus that exists only
    /// while trying or asleep.
    #[test]
    fn the_floor_takes_warmth_from_a_sleeper() {
        let data = catalog();
        let mut w = asleep(&data, &[]);
        assert_eq!(w.bed_warmth(), -2000);
        assert_eq!(w.bed_bonus(), Some(-400));
        w.needs.as_mut().unwrap().sleeping = false;
        assert_eq!(w.bed_bonus(), None);
    }

    /// A web walker brushes a thin web aside before trying to sleep and keeps
    /// a thick one.
    #[test]
    fn a_thin_web_is_brushed_aside() {
        let data = catalog();
        for (laid, left) in [(2, 0), (3, 3)] {
            let mut w = lying(&data, &["WEB_WALKER"]);
            w.seed_combat(42);
            w.enable_combat().unwrap();
            w.enable_environment(Calendar::new(0, 0, 14).unwrap(), 42)
                .unwrap();
            w.enable_thermoregulation().unwrap();
            w.enable_hazard_fields().unwrap();
            w.add_field(w.player, FieldKind::Web, laid).unwrap();
            w.brush_web_aside();
            assert_eq!(w.field_at(w.player, FieldKind::Web), left, "{laid}");
        }
    }

    /// BN's limit with EATDEAD, EATHEALTH and both: the lowest negative and
    /// the highest positive scale count, so both give the higher one alone.
    #[test]
    fn the_calorie_limit_takes_the_extremes() {
        let limit = |scales: &[f32]| super::capacity(scales.iter().copied());
        assert_eq!(limit(&[]), 17500);
        assert_eq!(limit(&[0.15]), 20125);
        assert_eq!(limit(&[0.3]), 22750);
        assert_eq!(limit(&[0.15, 0.3]), 22750);
        assert_eq!(limit(&[-0.5, 0.3]), 14000);
    }

    /// The noises of the world reach the bed: the test makes one as an
    /// explosion does, for a survivor who hears, one who is deafened for a
    /// while and one who is deaf for good. Only the first wakes.
    #[test]
    fn a_noise_of_the_world_reaches_the_bed() {
        let data = catalog();
        let woken = |traits: &[&str], deafened| {
            let mut w = lying(&data, traits);
            w.enable_senses(Calendar::new(0, 0, 14).unwrap()).unwrap();
            w.enable_environment(Calendar::new(0, 0, 14).unwrap(), 42)
                .unwrap();
            if deafened > 0 {
                w.deafen(deafened).unwrap();
                assert!(w.deafness().unwrap().total());
            }
            w.needs.as_mut().unwrap().sleeping = true;
            w.noise(Point { x: 2, y: 0 }, 120, 100);
            w.needs().unwrap().sleep.ended
        };
        assert_eq!(woken(&[], 0), Some(Wake::Noise));
        assert_eq!(woken(&[], 600), None);
        assert_eq!(woken(&["DEAF"], 0), None);
    }

    /// A nap that waits is dropped when the survivor dies in the same action,
    /// and a refused sleep keeps its cause. Both states must pass the check
    /// that a load runs.
    #[test]
    fn a_dropped_nap_leaves_a_loadable_save() {
        let data = catalog();
        let mut w = lying(&data, &[]);
        w.enable_environment(Calendar::new(0, 0, 14).unwrap(), 42)
            .unwrap();
        let n = w.needs.as_mut().unwrap();
        n.effect_symptoms
            .as_mut()
            .expect("symptoms")
            .add_forced_sleep(30, 0);
        n.sleep.force(Drowse::Nap);
        w.check_sleep_state().unwrap();
        w.hp = 0;
        assert!(!w.resolve_effect_sleep().unwrap());
        assert_eq!(w.sleep_report(), None);
        w.check_sleep_state().unwrap();
        let n = w.needs.as_mut().unwrap();
        n.sleep.force(Drowse::Nap);
        n.sleep.ended = Some(Wake::Refused);
        w.check_sleep_state().unwrap();
    }

    /// A warning can interrupt the very turn of a retry or a successful
    /// roll. Resume on that turn without losing the retry or silencing real
    /// danger after falling asleep with Lidless Eyes.
    #[test]
    fn sleep_danger_resumes_the_interrupted_roll() {
        let data = catalog();
        let warned = |traits: &[&str], fatigue| {
            let mut w = lying(&data, traits);
            w.enable_environment(Calendar::new(0, 0, 14).unwrap(), 42)
                .unwrap();
            w.advance_time((HALF_HOUR as u32 - 1) * MOVES_PER_TURN)
                .unwrap();
            w.needs.as_mut().unwrap().fatigue = fatigue;
            w.spawn_monster(Point { x: 2, y: 0 }, "mon_zombie").unwrap();
            w.try_sleep(3 * MOVES_PER_TURN, Nearby::Ask).unwrap();
            assert_eq!(w.elapsed_moves, HALF_HOUR * SECOND);
            assert!(w.sleep_danger());
            assert!(w.take_body_news().woke.is_none());
            w
        };
        let mut w = warned(&[], 0);
        w.continue_past_danger(true).unwrap();
        assert!(w.take_body_news().asked);
        assert!(!w.sleep_danger());
        assert_eq!(w.elapsed_moves, HALF_HOUR * SECOND);
        let attempt = w.needs().unwrap().sleep.attempt.unwrap();
        assert_eq!(attempt.until, (HALF_HOUR + 2) * SECOND);
        assert_eq!(attempt.nearby, Nearby::Ignore);
        let mut w = warned(&["SEESLEEP"], 1000);
        w.continue_past_danger(true).unwrap();
        let report = w.take_body_news().woke.unwrap();
        assert_eq!((report.slept, report.ended), (true, Some(Wake::Danger)));
        assert_eq!(w.elapsed_moves, HALF_HOUR * SECOND);
        assert!(!w.sleep_question());
    }

    /// The answer "do not ask again" lasts as BN's `sleep_query` does. An
    /// attempt that an interruption ends, or whose roll succeeds, forgets it.
    /// Sleep that nobody chose keeps it. Each case starts with the answer
    /// given and looks at it afterwards.
    #[test]
    fn an_interrupted_attempt_asks_again() {
        let data = catalog();
        let quiet = |w: &World<'_>| w.needs().unwrap().sleep.quiet;
        let attempting = |w: &mut World<'_>| {
            w.needs.as_mut().unwrap().sleep.quiet = true;
            w.set_attempt(360_000, Nearby::Stop);
            w.needs.as_mut().unwrap().live.trying = true;
        };
        let fresh = || {
            let mut w = lying(&data, &[]);
            w.enable_environment(Calendar::new(0, 0, 14).unwrap(), 42)
                .unwrap();
            w
        };
        for why in [Wake::Hurt, Wake::Pain] {
            let mut w = fresh();
            attempting(&mut w);
            match why {
                Wake::Hurt => w.damage_taken = 1,
                _ => w.spell_pain(-10),
            }
            assert!(w.attempt_step(true));
            assert_eq!(w.needs().unwrap().sleep.ended, Some(why));
            assert!(!quiet(&w), "{why:?}");
        }
        let mut w = fresh();
        attempting(&mut w);
        w.needs.as_mut().unwrap().fatigue = 1000;
        assert!(!w.attempt_step(true));
        assert!(w.needs().unwrap().sleeping && !quiet(&w));
        let mut w = fresh();
        w.needs.as_mut().unwrap().sleep.quiet = true;
        w.sleep_for(901).unwrap();
        assert!(quiet(&w));
    }

    /// BN gives no dodge to a survivor who tries to sleep or sleeps. The test
    /// asks for the dodge awake, in an attempt and asleep.
    #[test]
    fn a_sleeper_does_not_dodge() {
        let data = catalog();
        let mut w = lying(&data, &[]);
        w.seed_combat(42);
        w.enable_combat().unwrap();
        w.enable_environment(Calendar::new(0, 0, 14).unwrap(), 42)
            .unwrap();
        let dodge = |w: &mut World| w.survivor_avoidance(0, &Default::default());
        assert!(dodge(&mut w) > 0.);
        w.needs.as_mut().unwrap().live.trying = true;
        assert_eq!(dodge(&mut w), 0.);
        let n = w.needs.as_mut().unwrap();
        n.live.trying = false;
        n.sleeping = true;
        assert_eq!(dodge(&mut w), 0.);
    }

    /// A resident has the fixed calorie limit and no sleep state. An edited
    /// limit would overflow in the next digestion.
    #[test]
    fn a_resident_keeps_the_fixed_needs() {
        let data = catalog();
        let w = lying(&data, &[]);
        let mut needs = w.needs().unwrap().clone();
        needs.disease = None;
        needs.infestation = None;
        needs.validate(100).unwrap();
        let mut huge = needs.clone();
        huge.healthy_kcal = i32::MAX;
        huge.stored_kcal = i32::MAX;
        huge.hunger = 0;
        assert!(huge.validate(100).is_err());
        let mut slept = needs.clone();
        slept.sleep.cough(0);
        assert!(slept.validate(100).is_err());
        let mut bound = needs;
        bound.sleep_data = Some(1);
        assert!(bound.validate(100).is_err());
    }

    /// An edited save may hold any fatigue and stimulant. Neither the chance
    /// nor the light roll may overflow.
    #[test]
    fn extreme_values_do_not_overflow() {
        let data = catalog();
        let mut w = lying(&data, &[]);
        w.enable_environment(Calendar::new(0, 0, 14).unwrap(), 42)
            .unwrap();
        for (fatigue, stimulant) in [(i32::MAX, i32::MIN), (i32::MAX, i32::MAX), (0, i32::MAX)] {
            let n = w.needs.as_mut().unwrap();
            n.fatigue = fatigue;
            n.stimulant = stimulant;
            let outlook = w.sleep_outlook();
            assert!(matches!(outlook, Outlook::Certain | Outlook::Never));
            let mut rolls = stream(42, "sleep_light", 1);
            spot::light_wakes(100, fatigue, true, &mut rolls);
        }
    }

    /// The comfort and warmth of furniture and traps and the sleeping aids
    /// of items change the rolls, so the fingerprint of a save holds them.
    #[test]
    fn the_fingerprint_holds_the_beds() {
        let hash = |comfort: i32, warmth: i32, trap: i32| {
            let rows = serde_json::json!([
                {"type":"terrain","id":"t_floor","name":"floor","move_cost":2,"symbol":"."},
                {"type":"furniture","id":"f_bed","name":"bed","symbol":"b","move_cost_mod":0,
                    "comfort":comfort,"floor_bedding_warmth":warmth,"required_str":-1},
                {"type":"trap","id":"tr_mat","name":"mat","symbol":"_","color":"red",
                    "visibility":0,"avoidance":0,"difficulty":0,"action":"none",
                    "comfort":trap}
            ]);
            let data = Catalog::from_json(&rows.to_string()).unwrap();
            let spec: MapSpec =
                serde_json::from_value(serde_json::json!({"rows":["."],"fill_ter":"t_floor"}))
                    .unwrap();
            World::new(spec.build(&data).unwrap(), Point { x: 0, y: 0 })
                .unwrap()
                .sleep_data()
        };
        let base = hash(5, 1000, 3);
        assert_eq!(base, hash(5, 1000, 3));
        for changed in [hash(4, 1000, 3), hash(5, 800, 3), hash(5, 1000, 2)] {
            assert_ne!(base, changed);
        }
        let real = catalog();
        let aids = real
            .recipe_catalog()
            .unwrap()
            .with_quality("SLEEP_AID")
            .count();
        assert!(aids >= 22, "{aids}");
    }

    /// What: coalesced `World::sleep` matches forced 1-second sleep stepping
    /// byte-for-byte in dark rest, bright daylight (`Wake::Bright`), cold air
    /// (`Wake::Cold`), alarm wake (`Wake::Alarm`), pain recovery, and half-hour
    /// attempt ask.
    /// Why: P1-3 sleep tick coalescing must preserve 100% deterministic wake
    /// timing, fatigue/debt recovery, and snapshot bytes across all wake paths.
    /// How: run identical worlds with default coalescing vs `force_single_second`
    /// and assert byte-identical `WorldSnapshot` and `SleepReport`.
    #[test]
    fn coalesced_sleep_matches_one_second_stepping_across_wake_conditions() {
        let data = catalog();
        let build = |hour: u8, fatigue: i32, pain: u16| {
            let mut w = lying(&data, &[]);
            w.enable_senses(Calendar::new(0, hour, 14).unwrap())
                .unwrap();
            w.enable_environment(Calendar::new(0, hour, 14).unwrap(), 42)
                .unwrap();
            w.enable_thermoregulation().unwrap();
            w.needs.as_mut().unwrap().fatigue = fatigue;
            if pain > 0 {
                w.injuries.as_mut().unwrap().set_pain(pain);
            }
            w
        };
        fn assert_parity<'a>(
            label: &str,
            mut fast: World<'a>,
            mut slow: World<'a>,
            dur: u32,
        ) -> World<'a> {
            fast.sleep(dur).unwrap();
            slow.needs.as_mut().unwrap().live.force_single_second = true;
            slow.sleep(dur).unwrap();
            slow.needs.as_mut().unwrap().live.force_single_second = false;
            assert_eq!(fast.elapsed_moves, slow.elapsed_moves, "{label}");
            assert_eq!(fast.sleep_report(), slow.sleep_report(), "{label}");
            assert_eq!(fast.sleep_question(), slow.sleep_question(), "{label}");
            assert_eq!(
                serde_json::to_vec(&fast.snapshot().unwrap()).unwrap(),
                serde_json::to_vec(&slow.snapshot().unwrap()).unwrap(),
                "{label}"
            );
            fast
        }

        // 1) Dark room full 8h sleep.
        let dark = assert_parity(
            "dark_8h",
            build(0, 420, 0),
            build(0, 420, 0),
            8 * 3600 * MOVES_PER_TURN,
        );
        assert_eq!(dark.sleep_report().unwrap().ended, Some(Wake::TimeUp));

        // 2) Dark room with pain recovery over 2h.
        let pain = assert_parity(
            "pain_2h",
            build(0, 420, 12),
            build(0, 420, 12),
            2 * 3600 * MOVES_PER_TURN,
        );
        assert!(pain.injuries().unwrap().pain() < 12);

        // 3) Bright daylight wake (`Wake::Bright` exact second).
        let lit = assert_parity(
            "daylight_8h",
            build(12, 320, 0),
            build(12, 320, 0),
            8 * 3600 * MOVES_PER_TURN,
        );
        assert!(
            matches!(
                lit.sleep_report().unwrap().ended,
                Some(Wake::Bright | Wake::Rested | Wake::TimeUp)
            ),
            "{:?}",
            lit.sleep_report()
        );

        // 4) Alarm wake on an exact off-minute second (1h 0m 13s = 3613s).
        let alarm_kind = data.item_kind("alarmclock").unwrap();
        let mut a_fast = build(0, 420, 0);
        let mut a_slow = build(0, 420, 0);
        for w in [&mut a_fast, &mut a_slow] {
            w.give_starting_item(alarm_kind).unwrap();
            w.advance_time(13 * MOVES_PER_TURN).unwrap();
            w.set_alarm(1).unwrap();
        }
        let alarmed = assert_parity("alarm_3613s", a_fast, a_slow, 8 * 3600 * MOVES_PER_TURN);
        assert_eq!(alarmed.elapsed_moves, 3613 * SECOND);
        assert_eq!(alarmed.sleep_report().unwrap().ended, Some(Wake::Alarm));

        // 5) Trying to sleep (low fatigue) stops at exact 30m ask boundary.
        let trying = assert_parity(
            "trying_ask",
            build(0, 50, 0),
            build(0, 50, 0),
            2 * 3600 * MOVES_PER_TURN,
        );
        assert!(trying.sleep_question());
        assert_eq!(trying.elapsed_moves, 1800 * SECOND);

        // 6) Outdoor spring dawn light ramp (seeds 9 & 31 cross integer light mid-minute).
        let dawn_data = Catalog::from_json(
            &serde_json::json!([
                {"type":"terrain","id":"t_dirt","name":"soil","move_cost":2,"symbol":".","flags":["TRANSPARENT"]},
                {"type":"base_weather","id":"default","spring_temp":20,"summer_temp":20,"autumn_temp":20,"winter_temp":20,
                 "base_wind":"0 km/h","base_wind_season_variation":100,"temperature_noise_amplitude":0,"temperature_daily_amplitude":0,
                 "weather_types":["clear"]},
                {"type":"weather_type","id":"clear","precip":"none"}
            ])
            .to_string(),
        )
        .unwrap();
        let build_dawn = |seed: u64, fatigue: i32| {
            let spec: MapSpec =
                serde_json::from_value(serde_json::json!({"rows":["..."],"fill_ter":"t_dirt"}))
                    .unwrap();
            let mut w = World::new(spec.build(&dawn_data).unwrap(), Point { x: 1, y: 0 }).unwrap();
            w.enable_wave(crate::Wave::CURRENT).unwrap();
            w.set_survivor(Survivor::new(&dawn_data)).unwrap();
            w.enable_injuries().unwrap();
            w.enable_needs().unwrap();
            w.enable_disease_progression().unwrap();
            w.enable_parasites().unwrap();
            w.enable_senses(Calendar::new(0, 6, 14).unwrap()).unwrap();
            w.enable_environment(Calendar::new(0, 6, 14).unwrap(), seed)
                .unwrap();
            w.enable_thermoregulation().unwrap();
            w.needs.as_mut().unwrap().fatigue = fatigue;
            w
        };
        // Forced-asleep outdoor spring dawn (seed 9 at fatigue = 30 is the exact
        // mid-minute Wake::Bright repro from #485; seed 31 checks multi-minute ramp).
        for (seed, fatigue, expect_bright) in [(9_u64, 30, true), (31_u64, 30, false)] {
            let mut fast = build_dawn(seed, fatigue);
            let mut slow = build_dawn(seed, fatigue);
            fast.sleep_for(3600).unwrap();
            slow.needs.as_mut().unwrap().live.force_single_second = true;
            slow.sleep_for(3600).unwrap();
            slow.needs.as_mut().unwrap().live.force_single_second = false;
            assert_eq!(fast.elapsed_moves, slow.elapsed_moves, "dawn_for_{seed}");
            assert_eq!(fast.sleep_report(), slow.sleep_report(), "dawn_for_{seed}");
            if expect_bright {
                assert_eq!(
                    fast.sleep_report().unwrap().ended,
                    Some(Wake::Bright),
                    "dawn_for_{seed}"
                );
            }
            assert_eq!(
                serde_json::to_vec(&fast.snapshot().unwrap()).unwrap(),
                serde_json::to_vec(&slow.snapshot().unwrap()).unwrap(),
                "dawn_for_{seed}"
            );
        }

        // 7) Freezing cold wake (`Wake::Cold`) exact-second & snapshot parity.
        let cold_data = Catalog::from_json(
            &serde_json::json!([
                {"type":"terrain","id":"t_dirt","name":"soil","move_cost":2,"symbol":".","flags":["TRANSPARENT"]},
                {"type":"base_weather","id":"default","spring_temp":-20,"summer_temp":-20,"autumn_temp":-20,"winter_temp":-20,
                 "base_wind":"0 km/h","base_wind_season_variation":100,"temperature_noise_amplitude":0,"temperature_daily_amplitude":0,
                 "weather_types":["clear"]},
                {"type":"weather_type","id":"clear","precip":"none"}
            ])
            .to_string(),
        )
        .unwrap();
        let build_cold = || {
            let spec: MapSpec =
                serde_json::from_value(serde_json::json!({"rows":["..."],"fill_ter":"t_dirt"}))
                    .unwrap();
            let mut w = World::new(spec.build(&cold_data).unwrap(), Point { x: 0, y: 0 }).unwrap();
            w.enable_wave(crate::Wave::CURRENT).unwrap();
            w.set_survivor(Survivor::new(&cold_data)).unwrap();
            w.enable_injuries().unwrap();
            w.enable_needs().unwrap();
            w.enable_disease_progression().unwrap();
            w.enable_parasites().unwrap();
            w.enable_senses(Calendar::new(0, 0, 14).unwrap()).unwrap();
            w.enable_environment(Calendar::new(0, 0, 14).unwrap(), 42)
                .unwrap();
            w.enable_thermoregulation().unwrap();
            w.needs.as_mut().unwrap().fatigue = 300;
            w
        };
        let mut cold_fast = build_cold();
        let mut cold_slow = build_cold();
        cold_fast.sleep_for(30 * 60).unwrap();
        cold_slow.needs.as_mut().unwrap().live.force_single_second = true;
        cold_slow.sleep_for(30 * 60).unwrap();
        cold_slow.needs.as_mut().unwrap().live.force_single_second = false;
        assert_eq!(
            cold_fast.elapsed_moves, cold_slow.elapsed_moves,
            "cold_wake"
        );
        assert_eq!(
            cold_fast.sleep_report(),
            cold_slow.sleep_report(),
            "cold_wake"
        );
        assert_eq!(cold_fast.sleep_report().unwrap().ended, Some(Wake::Cold));
        assert_eq!(
            serde_json::to_vec(&cold_fast.snapshot().unwrap()).unwrap(),
            serde_json::to_vec(&cold_slow.snapshot().unwrap()).unwrap(),
            "cold_wake"
        );

        // 8) Transient parasite blindness expires mid-minute in daylight -> exact Wake::Bright.
        let mut pb_fast = build(12, 30, 0);
        let mut pb_slow = build(12, 30, 0);
        for w in [&mut pb_fast, &mut pb_slow] {
            w.needs
                .as_mut()
                .unwrap()
                .infestation
                .as_mut()
                .unwrap()
                .blind_seconds = 10;
        }
        assert!(pb_fast.parasite_blind());
        pb_fast.sleep_for(3600).unwrap();
        pb_slow.needs.as_mut().unwrap().live.force_single_second = true;
        pb_slow.sleep_for(3600).unwrap();
        pb_slow.needs.as_mut().unwrap().live.force_single_second = false;
        assert_eq!(
            pb_fast.elapsed_moves, pb_slow.elapsed_moves,
            "parasite_blind"
        );
        assert_eq!(
            pb_fast.sleep_report(),
            pb_slow.sleep_report(),
            "parasite_blind"
        );
        assert_eq!(
            serde_json::to_vec(&pb_fast.snapshot().unwrap()).unwrap(),
            serde_json::to_vec(&pb_slow.snapshot().unwrap()).unwrap(),
            "parasite_blind"
        );
    }
}
