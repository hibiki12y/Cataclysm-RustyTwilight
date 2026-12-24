//! player_morale from morale.cpp: one list with every reason for the mood of
//! the survivor. Entries of one type about the same item share a row. Each row
//! holds its first strength, a plateau, a decay and its age. The level is the
//! root of the squared good entries less the root of the squared bad ones.
//!
//! Only games with the rules of wave 2 have a ledger. Older ones keep their
//! two timed entries in `taste.rs` and `play.rs`.
use std::collections::BTreeSet;

use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::Training;
use crate::{catalog::EffectMood, Catalog};

const FOOD_BAD: &str = "morale_food_bad";
const PET_PLAY: &str = "morale_play_with_pet";
const FUNGICIDE: &str = "fungicide";
const OPTIMIST: &str = "morale_perm_optimist";
const BAD_TEMPER: &str = "morale_perm_badtemper";
/// The two traits that also scale every other entry.
const TEMPERS: [(&str, &str, i32); 2] =
    [("OPTIMISTIC", OPTIMIST, 9), ("BADTEMPER", BAD_TEMPER, -9)];
/// BN renews these entries every minute while the survivor has a trait, so a
/// save gives them only one minute. An import keeps the saved strength.
const RENEWED: [(&str, &[&str]); 4] = [
    ("morale_perm_hoarder", &["HOARDER"]),
    ("morale_perm_nomad", &["NOMAD", "NOMAD2", "NOMAD3"]),
    ("morale_perm_noface", &["PROF_FOODP"]),
    ("morale_perm_fpmode_on", &["PROF_FOODP"]),
];
/// Effects without a mood of their own that change the whole level.
const PROZAC: &str = "took_prozac";
const PROZAC_REACTION: &str = "took_prozac_bad";
const DAMAGED_SOUL: &str = "damaged_soul";

const ROWS: usize = 4096;
const POINTS: i32 = 100_000;
/// The strongest entry that a game adds. No cause in BN gives more.
const GAINED: i32 = 1000;
const MINUTE: i32 = 60;
const HOUR: i32 = 60 * MINUTE;
/// When the taste of fungicide and the play with a pet end and start to fade.
const DOSE_CLOCK: (i32, i32) = (12 * HOUR, 6 * HOUR);
const PLAY_CLOCK: (i32, i32) = (5 * HOUR, 25 * MINUTE);
/// Ten years. It keeps every sum of two clocks within the numbers.
const LONGEST: i32 = 10 * 365 * 24 * HOUR;

/// What an entry is about, next to its type.
#[derive(Clone, Debug, Default, Eq, Ord, PartialEq, PartialOrd, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MoraleSubject {
    #[default]
    None,
    /// The id of a meal or a book.
    Item(String),
    /// The id of the effect that holds the entry.
    Effect(String),
}

impl MoraleSubject {
    fn is_none(&self) -> bool {
        *self == Self::None
    }
}

/// A new reason for a good or bad mood, as in Character::add_morale.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MoraleGain<'a> {
    pub kind: &'a str,
    pub subject: MoraleSubject,
    pub bonus: i32,
    /// The strongest the entry can get. 0 means no limit unless it is capped.
    pub max: i32,
    /// Seconds until the entry is gone. Permanent types cannot be added: they
    /// belong to a trait or an effect.
    pub lasts: i32,
    /// Seconds until the entry starts to fade.
    pub fades: i32,
    /// Add the points up to the limit and always restart the clock.
    pub capped: bool,
}

/// One row of the ledger with the points that it is worth right now.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct MoraleSource {
    /// An id of morale_types.json or [`MoraleSource::RECENT`].
    pub kind: String,
    #[serde(skip_serializing_if = "MoraleSubject::is_none")]
    pub subject: MoraleSubject,
    pub points: i32,
}

impl MoraleSource {
    /// CRT sums fights, treatments and meals that have no BN entry yet.
    pub const RECENT: &'static str = "crt_recent_events";
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    kind: String,
    #[serde(default, skip_serializing_if = "MoraleSubject::is_none")]
    subject: MoraleSubject,
    /// Before the decay.
    bonus: i32,
    /// Seconds from the start. A permanent entry has 0.
    duration: i32,
    /// It can be negative after a second entry of the opposite sign.
    decay_start: i32,
    age: i32,
}

/// An effect that holds a mood or changes the level while its clock runs.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Drug {
    effect: String,
    seconds: u32,
    intensity: u16,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    mood: Option<EffectMood>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Ledger {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    entries: Vec<Entry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    drugs: Vec<Drug>,
}

/// What a saved game may have done to the ledger of its start.
pub(crate) struct MoodRules<'a> {
    pub data: &'a Catalog,
    /// Calendar minutes and turns since the start.
    pub minutes: u64,
    pub turns: u64,
    pub moved: bool,
    /// Whether this game has the taste of fungicide and the play with pets.
    pub fungicide: bool,
    pub pet_play: bool,
    /// The timed effects that play started or changed, each with the time of
    /// a dose. Nothing when play left the effects of the start alone.
    pub doses: Option<Vec<(&'a str, u32)>>,
    /// The effects that a blood filter has removed in play.
    pub purged: &'a [&'a str],
}

/// logarithmic_range: 1 at the start of the decay and 0 from its end on. The
/// old clock of an entry can lie behind the end after a gain that shortens it.
pub(super) fn fade(after: i32, span: i32) -> f64 {
    if after >= span {
        return 0.0;
    }
    let progress = f64::from(after) / f64::from(span);
    let logistic = |t: f64| 1.0 / (1.0 + (-t).exp());
    (logistic(4.0 - 8.0 * progress) - logistic(-4.0)) / (logistic(4.0) - logistic(-4.0))
}

/// The remaining part of the old time, unless the new time prolongs it.
fn pick_time(remaining: i32, new: i32, same_sign: bool) -> i32 {
    if same_sign && remaining <= new {
        new
    } else {
        remaining
    }
}

fn limit(bonus: i32, max: i32, capped: bool) -> i32 {
    if bonus.abs() > max.abs() && (max != 0 || capped) {
        max
    } else {
        bonus
    }
}

fn valid_id(id: &str) -> bool {
    !id.trim().is_empty() && id.len() <= 256 && !id.chars().any(char::is_control)
}

fn seconds(minutes: u64) -> i32 {
    i32::try_from(minutes.saturating_mul(60)).unwrap_or(i32::MAX)
}

impl Entry {
    fn permanent(&self) -> bool {
        self.duration == 0
    }

    fn expired(&self) -> bool {
        self.bonus == 0 || !self.permanent() && self.age >= self.duration
    }

    /// The points after the decay. BN drops the rest.
    fn net(&self) -> i32 {
        if self.permanent() || self.age <= self.decay_start {
            return self.bonus;
        }
        let after = self.age - self.decay_start;
        (f64::from(self.bonus) * fade(after, self.duration - self.decay_start)) as i32
    }

    fn temper(&self) -> bool {
        TEMPERS.iter().any(|(_, kind, _)| self.kind == *kind)
    }

    /// A row that a BN save or a game with a ledger can hold. The clock of a
    /// follower runs in turns, so an age need not be a whole minute.
    fn valid(&self) -> bool {
        let known = if self.dose() {
            // No clock of a dose is longer than that of a new one.
            (-90..=90).contains(&self.bonus)
                && (1..=DOSE_CLOCK.0).contains(&self.duration)
                && self.decay_start <= DOSE_CLOCK.1
        } else if self.kind == PET_PLAY {
            (3..=10).contains(&self.bonus) && self.subject.is_none()
        } else {
            (-POINTS..=POINTS).contains(&self.bonus)
        };
        known
            && valid_id(&self.kind)
            && match &self.subject {
                MoraleSubject::None => true,
                MoraleSubject::Item(id) => valid_id(id),
                // The effect itself holds this entry.
                MoraleSubject::Effect(_) => false,
            }
            && (0..=LONGEST).contains(&self.duration)
            && (-LONGEST..=LONGEST).contains(&self.decay_start)
            && self.age >= 0
            && !self.expired()
    }

    /// Whether the entry can have started during the game. `old` is the row
    /// that it replaced.
    fn earned(&self, old: Option<&Self>, rules: &MoodRules<'_>) -> bool {
        // `valid` knows the strength of the first two.
        if self.dose() {
            // Every dose restarts the clock, unless it reduces a good entry.
            let fresh = self.bonus < 0 && (self.duration, self.decay_start) == DOSE_CLOCK;
            rules.fungicide && (fresh || old.is_some_and(|e| e.bonus > 0))
        } else if self.kind == PET_PLAY {
            // The longer one of the old and the new clock stays.
            let (end, start) = old.map_or((0, 0), |e| (e.duration, e.decay_start));
            rules.pet_play
                && (PLAY_CLOCK.0..=PLAY_CLOCK.0.max(end)).contains(&self.duration)
                && (PLAY_CLOCK.1..=PLAY_CLOCK.1.max(start)).contains(&self.decay_start)
        } else if self.temper() {
            // The next action drops it again without the trait.
            let given =
                |(_, kind, bonus): &(&str, &str, i32)| self.kind == *kind && self.bonus == *bonus;
            self.subject.is_none()
                && self.permanent()
                && self.decay_start == 0
                && TEMPERS.iter().any(given)
        } else {
            let known = rules.data.morale_type(&self.kind);
            known.is_some_and(|t| !t.permanent)
                && !self.permanent()
                && !self.renewed()
                && match &self.subject {
                    MoraleSubject::Item(id) => rules.data.has_item(id),
                    _ => true,
                }
                && self.bonus.abs() <= old.map_or(0, |e| e.bonus.abs()).max(GAINED)
        }
    }

    /// The taste of fungicide.
    fn dose(&self) -> bool {
        self.kind == FOOD_BAD && self.about(FUNGICIDE)
    }

    fn renewed(&self) -> bool {
        RENEWED.iter().any(|(kind, _)| self.kind == *kind)
    }

    fn about(&self, item: &str) -> bool {
        matches!(&self.subject, MoraleSubject::Item(id) if id == item)
    }

    /// player_morale::morale_point::add
    fn add(&mut self, gain: &MoraleGain<'_>) {
        let same_sign = (self.bonus > 0) == (gain.max > 0);
        if gain.capped {
            self.duration = gain.lasts;
            self.decay_start = gain.fades;
        } else {
            self.duration = pick_time(self.duration - self.age, gain.lasts, same_sign);
            self.decay_start = pick_time(self.decay_start - self.age, gain.fades, same_sign);
        }
        let old = self.net();
        let sum = if gain.capped || !same_sign {
            old.saturating_add(gain.bonus)
        } else {
            f64::from(old).hypot(f64::from(gain.bonus)) as i32 * self.bonus.signum()
        };
        let most = self.bonus.abs().max(GAINED);
        self.bonus = limit(sum, gain.max, gain.capped).clamp(-most, most);
        self.age = 0;
    }
}

impl Drug {
    fn valid(&self) -> bool {
        valid_id(&self.effect)
            && (1..=i32::MAX as u32).contains(&self.seconds)
            && (1..=1000).contains(&self.intensity)
            && match self.effect.as_str() {
                PROZAC | PROZAC_REACTION => true,
                _ => self.mood.is_some(),
            }
    }

    /// The effect after some seconds, or nothing once it has ended.
    fn after(&self, seconds: u32) -> Option<Self> {
        if seconds == 0 {
            return Some(self.clone());
        }
        let left = self.seconds.checked_sub(seconds).filter(|&n| n > 0)?;
        let intensity = match &self.mood {
            Some(mood) => mood.intensity(left, self.intensity),
            None => self.intensity,
        };
        Some(Self {
            seconds: left,
            intensity,
            ..self.clone()
        })
    }
}

/// Points of one entry after the character of the survivor.
#[derive(Clone, Copy)]
struct Temper {
    good: f64,
    bad: f64,
}

impl Temper {
    fn scale(self, points: i32) -> i32 {
        (f64::from(points) * if points > 0 { self.good } else { self.bad }) as i32
    }
}

impl Ledger {
    pub(crate) const TEMPERS: [&'static str; 2] = [TEMPERS[0].0, TEMPERS[1].0];

    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty() && self.drugs.is_empty()
    }

    /// Read player.morale. Rows of effects are left out, because their
    /// effects rebuild them. `has` tells whether the survivor has a trait.
    pub(crate) fn read(
        rows: &Value,
        data: &Catalog,
        has: impl Fn(&str) -> bool,
        warnings: &mut BTreeSet<String>,
    ) -> Result<Self> {
        let mut result = Self::default();
        let rows = match rows {
            Value::Null => &[][..],
            rows => rows.as_array().context("invalid BN morale")?,
        };
        ensure!(rows.len() <= ROWS, "too many BN morale entries");
        for row in rows {
            let kind = row["type"].as_str().context("missing BN morale type")?;
            let Some(subject) = read_subject(row)? else {
                continue;
            };
            let known = match &subject {
                MoraleSubject::Item(id) => data.has_item(id),
                _ => true,
            };
            let builtin = [FOOD_BAD, PET_PLAY, OPTIMIST, BAD_TEMPER].contains(&kind);
            if !known || !builtin && data.morale_type(kind).is_none() {
                warnings.insert(
                    "Mood entries of unknown types or about unknown items were omitted.".into(),
                );
                continue;
            }
            let number = |key: &str, missing: i32| {
                row.get(key).map_or(Ok(missing), |n| {
                    i32::deserialize(n).with_context(|| format!("invalid BN morale {key}"))
                })
            };
            let mut entry = Entry {
                kind: kind.to_owned(),
                subject,
                bonus: number("bonus", 0)?,
                duration: number("duration", 6 * 60)?,
                decay_start: number("decay_start", 3 * 60)?,
                age: number("age", 0)?,
            };
            ensure!(
                entry.valid()
                    && (!entry.permanent()
                        || entry.temper()
                        || data.morale_type(kind).is_some_and(|t| t.permanent)),
                "invalid BN morale entry {kind}"
            );
            let held = |(kind, traits): &(&str, &[&str])| {
                entry.kind == *kind && traits.iter().any(|id| has(id))
            };
            if RENEWED.iter().any(held) {
                (entry.duration, entry.decay_start) = (0, 0);
            }
            result.entries.push(entry);
        }
        for (id, _, _) in TEMPERS {
            result.set_temper(id, has(id));
        }
        result.validate()?;
        Ok(result)
    }

    /// Take over an active effect that holds a mood. The answer is whether
    /// the effect is known here.
    pub(crate) fn read_effect(
        &mut self,
        effect: &str,
        seconds: u32,
        intensity: u16,
        data: &Catalog,
    ) -> bool {
        let mood = data.effect_mood(effect).cloned();
        let known = mood.is_some() || matches!(effect, PROZAC | PROZAC_REACTION);
        if known && seconds > 0 && !self.drugs.iter().any(|d| d.effect == effect) {
            self.drugs.push(Drug {
                effect: effect.to_owned(),
                seconds,
                intensity,
                mood,
            });
        }
        known
    }

    /// Tell when a row belongs to an effect that the save no longer has.
    pub(crate) fn check_effects(&self, rows: &Value, warnings: &mut BTreeSet<String>) {
        let active = |id: &Value| self.drugs.iter().any(|d| *id == d.effect.as_str());
        let mut subjects = rows.as_array().into_iter().flatten().map(|r| &r["subtype"]);
        if subjects.any(|s| s["subtype_type"] == "by_effect" && !active(&s["eff_type"])) {
            warnings.insert("Mood entries of inactive effects were omitted.".into());
        }
    }

    /// The import keeps the rules of its effects. They must be those of the
    /// data that the new game uses.
    pub(crate) fn check_rules(&self, data: &Catalog) -> Result<()> {
        ensure!(
            self.drugs
                .iter()
                .all(|d| data.effect_mood(&d.effect) == d.mood.as_ref()),
            "changed mood of a BN effect"
        );
        Ok(())
    }

    pub(crate) fn has_fungicide(&self) -> bool {
        self.find(FOOD_BAD, FUNGICIDE).is_some()
    }

    pub(crate) fn validate(&self) -> Result<()> {
        let mut seen = BTreeSet::new();
        for entry in &self.entries {
            ensure!(
                entry.valid() && seen.insert((&entry.kind, &entry.subject)),
                "invalid or duplicate morale entry {}",
                entry.kind
            );
        }
        let mut effects = BTreeSet::new();
        ensure!(
            self.entries.len() <= ROWS + TEMPERS.len()
                && self
                    .drugs
                    .iter()
                    .all(|d| d.valid() && effects.insert(&d.effect)),
            "invalid mood effects"
        );
        Ok(())
    }

    fn find(&self, kind: &str, item: &str) -> Option<&Entry> {
        self.entries
            .iter()
            .find(|e| e.kind == kind && e.about(item))
    }

    fn pet_play(&self) -> Option<&Entry> {
        self.entries.iter().find(|e| e.kind == PET_PLAY)
    }

    fn add(&mut self, gain: &MoraleGain<'_>) {
        let found = self
            .entries
            .iter_mut()
            .find(|e| e.kind == gain.kind && e.subject == gain.subject);
        match found {
            Some(entry) => entry.add(gain),
            None => self.entries.push(Entry {
                kind: gain.kind.to_owned(),
                subject: gain.subject.clone(),
                bonus: limit(gain.bonus, gain.max, gain.capped),
                duration: gain.lasts,
                decay_start: gain.fades,
                age: 0,
            }),
        }
        self.entries.retain(|e| !e.expired());
    }

    /// Whether the survivor has one of the two tempers can change with a
    /// mutation. The entry has no clock, so it comes and goes at once. A save
    /// can hold one of another strength, which no trait has given.
    fn set_temper(&mut self, id: &str, present: bool) {
        for (_, kind, bonus) in TEMPERS.iter().filter(|(temper, _, _)| *temper == id) {
            if !present {
                self.entries
                    .retain(|e| e.kind != *kind || e.bonus != *bonus);
            } else if !self.entries.iter().any(|e| e.kind == *kind) {
                self.entries.push(Entry {
                    kind: (*kind).to_owned(),
                    subject: MoraleSubject::None,
                    bonus: *bonus,
                    duration: 0,
                    decay_start: 0,
                    age: 0,
                });
            }
        }
    }

    /// BN lets the entries age once per calendar minute, the effects every turn.
    fn advance(&mut self, minutes: u64, turns: u64) {
        for entry in &mut self.entries {
            entry.age = entry.age.saturating_add(seconds(minutes));
        }
        self.entries.retain(|e| !e.expired());
        let turns = u32::try_from(turns).unwrap_or(u32::MAX);
        self.drugs = self.drugs.iter().filter_map(|d| d.after(turns)).collect();
    }

    fn temper(&self) -> Temper {
        let has = |kind| self.entries.iter().any(|e| e.kind == kind);
        let mut temper = Temper {
            good: 1.0,
            bad: 1.0,
        };
        if has(OPTIMIST) {
            temper.good *= 1.2;
            temper.bad *= 0.8;
        }
        if has(BAD_TEMPER) {
            temper.good *= 0.8;
            temper.bad *= 1.2;
        }
        temper
    }

    /// Whether this ledger can follow from `initial` under these rules. All
    /// old entries age together. They may lag behind the clock, because time
    /// also passes for a survivor who has died.
    fn follows(&self, initial: &Self, rules: &MoodRules<'_>) -> bool {
        if !rules.moved {
            // A dose takes no time. `drugs_follow` judges the effects.
            return self.entries == initial.entries;
        }
        let spent = seconds(rules.minutes);
        let old = |e: &Entry| {
            initial
                .entries
                .iter()
                .find(|old| old.kind == e.kind && old.subject == e.subject)
        };
        let lag = |e: &Entry| {
            let start = old(e)?;
            let lag = e.age.checked_sub(start.age)?;
            let same = (e.bonus, e.duration, e.decay_start)
                == (start.bonus, start.duration, start.decay_start);
            (same && (0..=spent).contains(&lag) && lag % MINUTE == 0).then_some(lag)
        };
        let aged = self.entries.iter().filter_map(lag).max();
        // Nothing but its own decay ends these entries.
        let bound = |e: &Entry| {
            if e.permanent() {
                return !e.temper();
            }
            (e.kind == PET_PLAY || e.dose() && e.bonus < 0)
                && i64::from(e.age) + i64::from(spent) < i64::from(e.duration)
        };
        self.entries.iter().all(|e| {
            let new = e.age <= spent && e.age % MINUTE == 0 && e.earned(old(e), rules);
            new || lag(e).is_some_and(|n| Some(n) == aged)
        }) && initial.entries.iter().filter(|e| bound(e)).all(|start| {
            let mut rows = self.entries.iter();
            rows.any(|e| e.kind == start.kind && e.subject == start.subject)
        })
    }

    /// Each effect has aged from the start or comes from a dose in play.
    /// Only play ends one before its time.
    fn drugs_follow(&self, initial: &Self, rules: &MoodRules<'_>) -> bool {
        let turns = u32::try_from(rules.turns).unwrap_or(u32::MAX);
        let start = |d: &Drug| initial.drugs.iter().find(|old| old.effect == d.effect);
        let aged = |d: &Drug| {
            start(d).is_some_and(|old| {
                let spent = old.seconds.checked_sub(d.seconds);
                spent.is_some_and(|n| n <= turns && old.after(n).as_ref() == Some(d))
            })
        };
        let dosed = |d: &Drug| {
            let mut doses = rules.doses.iter().flatten();
            let valid_mood = match d.effect.as_str() {
                PROZAC | PROZAC_REACTION => d.mood.is_none(),
                _ => d.mood.is_some() && d.mood.as_ref() == rules.data.effect_mood(&d.effect),
            };
            valid_mood && doses.any(|&(id, seconds)| id == d.effect && d.seconds <= seconds)
        };
        let ended =
            |old: &Drug| rules.doses.is_some() && rules.data.effect_rule(&old.effect).is_some();
        let purged = |old: &Drug| rules.purged.contains(&old.effect.as_str());
        self.drugs.iter().all(|d| aged(d) || dosed(d))
            && initial.drugs.iter().all(|old| {
                old.seconds <= turns
                    || ended(old)
                    || purged(old)
                    || self.drugs.iter().any(|d| d.effect == old.effect)
            })
    }
}

/// The subject of a BN row, or nothing for a row that an effect holds.
fn read_subject(row: &Value) -> Result<Option<MoraleSubject>> {
    let name = |table: &Value, key: &str| -> Result<String> {
        let id = table[key].as_str().context("missing BN morale subject")?;
        Ok(id.to_owned())
    };
    let subtype = &row["subtype"];
    Ok(Some(match subtype["subtype_type"].as_str() {
        Some("single") => MoraleSubject::None,
        Some("by_item") => MoraleSubject::Item(name(subtype, "item_type")?),
        Some("by_effect") => return Ok(None),
        None if subtype.is_null() => match &row["item_type"] {
            Value::Null => MoraleSubject::None,
            Value::String(id) if id.is_empty() || id == "null" => MoraleSubject::None,
            _ => MoraleSubject::Item(name(row, "item_type")?),
        },
        _ => bail!("unknown BN morale subject"),
    }))
}

impl Training {
    /// Start the ledger of a new game with the temper of the survivor.
    pub(crate) fn open_ledger(&mut self) {
        let mut ledger = Ledger::default();
        for (id, _, _) in TEMPERS {
            ledger.set_temper(id, self.has_trait(id));
        }
        self.morale = 0;
        self.ledger = Some(ledger);
    }

    pub(crate) fn has_ledger(&self) -> bool {
        self.ledger.is_some()
    }

    /// A mutation can give or take the traits of [`Ledger::TEMPERS`].
    pub(crate) fn follow_temper(&mut self, has: [bool; 2]) {
        if let Some(ledger) = &mut self.ledger {
            for (id, present) in Ledger::TEMPERS.into_iter().zip(has) {
                ledger.set_temper(id, present);
            }
        }
    }

    /// Take the seconds and the intensity that are left of an effect with a
    /// mood, or nothing once play has ended it.
    pub(crate) fn follow_drug(
        &mut self,
        effect: &str,
        mood: Option<&EffectMood>,
        left: Option<(u32, u16)>,
    ) {
        let Some(ledger) = &mut self.ledger else {
            return;
        };
        let index = ledger.drugs.iter().position(|d| d.effect == effect);
        let drug = left.map(|(seconds, intensity)| Drug {
            effect: effect.to_owned(),
            seconds,
            intensity,
            mood: mood.cloned(),
        });
        match (index, drug) {
            (Some(i), Some(drug)) => ledger.drugs[i] = drug,
            (Some(i), None) => drop(ledger.drugs.remove(i)),
            (None, drug) => ledger.drugs.extend(drug),
        }
    }

    /// End the drugs of these effects, also those without a timed effect.
    pub(crate) fn purge_drugs(&mut self, effects: &[&str]) {
        if let Some(ledger) = &mut self.ledger {
            ledger
                .drugs
                .retain(|d| !effects.contains(&d.effect.as_str()));
        }
    }

    pub(crate) fn add_morale(&mut self, gain: &MoraleGain<'_>) {
        if let Some(ledger) = &mut self.ledger {
            ledger.add(gain);
        }
    }

    pub(crate) fn has_morale(&self, kind: &str) -> bool {
        self.ledger.as_ref().is_some_and(|ledger| {
            ledger
                .entries
                .iter()
                .any(|e| e.kind == kind && e.net() != 0)
        })
    }

    pub(crate) fn remove_morale(&mut self, kind: &str) {
        if let Some(ledger) = &mut self.ledger {
            ledger.entries.retain(|e| e.kind != kind);
        }
    }

    pub(crate) fn advance_ledger(&mut self, minutes: u64, turns: u64) {
        if let Some(ledger) = &mut self.ledger {
            ledger.advance(minutes, turns);
        }
    }

    /// Every reason for the current mood, the strongest first. A game with
    /// the rules before wave 2 has no list.
    pub fn morale_sources(&self) -> Vec<MoraleSource> {
        let Some(ledger) = &self.ledger else {
            return Vec::new();
        };
        let temper = ledger.temper();
        let source = |kind: &str, subject: MoraleSubject, points: i32| MoraleSource {
            kind: kind.to_owned(),
            subject,
            points: temper.scale(points),
        };
        let mut rows: Vec<_> = ledger
            .entries
            .iter()
            .map(|e| source(&e.kind, e.subject.clone(), e.net()))
            .collect();
        rows.extend(ledger.drugs.iter().filter_map(|d| {
            let mood = d.mood.as_ref()?;
            let subject = MoraleSubject::Effect(d.effect.clone());
            Some(source(&mood.kind, subject, mood.points(d.intensity)))
        }));
        if self.morale != 0 {
            let points = i32::from(self.morale);
            rows.push(source(MoraleSource::RECENT, MoraleSubject::None, points));
        }
        if self.soul_is_damaged() {
            let subject = MoraleSubject::Effect(DAMAGED_SOUL.to_owned());
            rows.push(source("morale_damaged_soul", subject, -20));
        }
        rows.sort_by(|a, b| {
            let order = |s: &MoraleSource| std::cmp::Reverse(s.points.abs());
            (order(a), &a.kind, &a.subject).cmp(&(order(b), &b.kind, &b.subject))
        });
        rows
    }

    fn soul_is_damaged(&self) -> bool {
        #[cfg(feature = "lua")]
        return self.damaged_soul;
        #[cfg(not(feature = "lua"))]
        false
    }

    /// player_morale::get_level
    pub(super) fn ledger_level(&self, ledger: &Ledger) -> i16 {
        let (mut good, mut bad) = (0.0, 0.0);
        for source in self.morale_sources() {
            let square = f64::from(source.points).powi(2);
            *if source.points > 0 {
                &mut good
            } else {
                &mut bad
            } += square;
        }
        let mut level = (f64::sqrt(good) - f64::sqrt(bad)) as i32;
        let took = |id: &str| ledger.drugs.iter().any(|d| d.effect == id);
        if took(PROZAC) {
            if level < 0 {
                level = (f64::from(level) * 0.25) as i32;
            }
            if took(PROZAC_REACTION) && level >= 0 {
                level = (f64::from(level) * 0.25) as i32;
            }
        }
        level.clamp(i16::MIN.into(), i16::MAX.into()) as i16
    }

    /// A ledger replaces the two older fields. A game never gains or loses it.
    pub(super) fn valid_ledger(&self, initial: &Self) -> bool {
        match (&self.ledger, &initial.ledger) {
            (None, None) => true,
            (Some(ledger), Some(_)) => {
                self.fungicide_morale.is_none()
                    && self.pet_play_morale.is_none()
                    && ledger.validate().is_ok()
            }
            _ => false,
        }
    }

    /// The answer is nothing for a game without a ledger. The effects have
    /// their own clock, which counts turns.
    pub(crate) fn mood_follows(&self, initial: &Self, rules: &MoodRules<'_>) -> Option<bool> {
        let (now, start) = (self.ledger.as_ref()?, initial.ledger.as_ref()?);
        Some(now.follows(start, rules) && now.drugs_follow(start, rules))
    }

    pub(super) fn ledger_pet_play(&self) -> Option<u16> {
        let ledger = self.ledger.as_ref()?;
        Some(ledger.pet_play().map_or(0, |e| e.net().max(0) as u16))
    }

    /// Activity handler play_with_pet: up to 10 points for five hours.
    pub(super) fn record_pet_play(&mut self, bonus: u16) {
        self.add_morale(&MoraleGain {
            kind: PET_PLAY,
            subject: MoraleSubject::None,
            bonus: bonus.into(),
            max: 10,
            lasts: PLAY_CLOCK.0,
            fades: PLAY_CLOCK.1,
            capped: false,
        });
    }

    /// Character::modify_morale: a bad taste lasts for twelve hours.
    pub(super) fn record_fungicide(&mut self, penalty: u16, cap: u16) {
        self.add_morale(&MoraleGain {
            kind: FOOD_BAD,
            subject: MoraleSubject::Item(FUNGICIDE.to_owned()),
            bonus: -i32::from(penalty),
            max: -i32::from(cap),
            lasts: DOSE_CLOCK.0,
            fades: DOSE_CLOCK.1,
            capped: false,
        });
    }
}

impl MoraleGain<'_> {
    /// Refuse what BN reports as an error, and values no save could hold.
    /// Fungicide, pets and traits set their entries themselves.
    pub(crate) fn check(&self, data: &Catalog) -> Result<()> {
        let kind = data
            .morale_type(self.kind)
            .with_context(|| format!("unknown morale type {}", self.kind))?;
        let reserved = self.kind == PET_PLAY
            || RENEWED.iter().any(|(renewed, _)| self.kind == *renewed)
            || self.kind == FOOD_BAD
                && matches!(&self.subject, MoraleSubject::Item(id) if id == FUNGICIDE);
        ensure!(
            (-GAINED..=GAINED).contains(&self.bonus)
                && (-GAINED..=GAINED).contains(&self.max)
                && (1..=LONGEST).contains(&self.lasts)
                && (0..=LONGEST).contains(&self.fades)
                && !kind.permanent
                && !reserved
                && match &self.subject {
                    MoraleSubject::None => true,
                    MoraleSubject::Item(id) => data.has_item(id),
                    MoraleSubject::Effect(_) => false,
                },
            "invalid morale entry {}",
            self.kind
        );
        Ok(())
    }
}
