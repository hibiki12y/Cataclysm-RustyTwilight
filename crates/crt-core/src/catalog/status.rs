//! The five deterministic character modifiers used by Character::reset_stats
//! and recalc_speed_bonus. Random symptoms use separate effect callbacks.

pub(crate) mod symptoms;
use super::Catalog;
use crate::world::gates;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use symptoms::SymptomRule;

// Only effects with a countdown are eligible here. Wounds, food poisoning,
// temperature, grabs, spells and indefinite statuses already use other clocks.
pub(crate) const IDS: &[&str] = &[
    "dazed",
    "antitoxin",
    "poison",
    "badpoison",
    "tpollen",
    "paralyzepoison",
    "glare",
    "snow_glare",
    "smoke",
    "teargas",
    "spores",
    "visuals",
    "rat",
    "shakes",
    "motor_seizure",
    "slimed",
    "blisters",
    "formication",
    "sap",
    "jetinjector",
    "stimpack",
    "adrenaline",
    "adrenaline_comedown",
    "adrenaline_mycus",
    "meth",
    "cig",
    "cocaine_high",
    "weed_high",
    "drunk",
    "asthma",
    "relax_gas",
    "datura",
    "lack_sleep",
    "zapped",
    "panacea",
    "supercharged",
    "migo_atmosphere",
    "fetid_goop",
    "command_buff",
];

pub(crate) const FERAL_LUCIDITY: &str = "feral_killed_recently";

/// Effects that only play can start, with the wave that added each one. The
/// import never reads this list, so a BN save brings what it always brought.
/// A row needs no other rule: its stat and symptom fields say all it does.
const PLAYED: &[(&str, u16)] = &[
    ("pkill1", 2),
    ("pkill2", 2),
    ("pkill3", 2),
    ("pkill_l", 2),
    ("hallu", gates::SM_SLEEP),
    ("onfire", gates::SM_ABLAZE),
    // Also used by COMBAT_CONTROL_ATTACKS.
    ("downed", gates::SM_ABLAZE),
    ("blind", gates::COMBAT_CONDITIONS),
    ("deaf", gates::COMBAT_CONDITIONS),
    ("corroding", gates::COMBAT_CONDITIONS),
    ("emp", gates::COMBAT_EMP_ELECTRIC_FIELD),
    ("contacts", gates::SM_SENSES),
    ("venom_dmg", gates::COMBAT_CONTACT_ATTACKS),
    ("venom_weaken", gates::COMBAT_CONTACT_ATTACKS),
    ("grabbed", gates::COMBAT_CONTACT_ATTACKS),
    ("got_checked", gates::ROBOT_NURSE),
    ("assisted", gates::ROBOT_NURSE),
    ("glowy_led", gates::SM_BIONIC_SURVIVAL),
    ("laserlocked", gates::COMBAT_CHICKENBOT),
    ("attention", gates::COMBAT_CONTROL_ATTACKS),
    ("teleglow", gates::COMBAT_CONTROL_ATTACKS),
    ("fearparalyze", gates::COMBAT_CONTROL_ATTACKS),
    ("nausea", gates::COMBAT_CONTROL_ATTACKS),
    ("amigara", gates::COMBAT_BOSS_POWERS),
    ("darkness", gates::COMBAT_BOSS_POWERS),
    ("mutating", gates::SM_VITAMINS),
    ("took_xanax", gates::SM_DRUGS),
    ("took_prozac", gates::SM_DRUGS),
    ("took_prozac_bad", gates::SM_DRUGS),
    ("took_flumed", gates::SM_DRUGS),
    ("took_antiasthmatic", gates::SM_DRUGS),
    ("took_antinarcoleptic", gates::SM_DRUGS),
    ("melatonin", gates::SM_DRUGS),
    ("fungal_rage", gates::SM_DRUGS),
    ("iodine", gates::SM_DRUGS),
    ("lactaid", gates::SM_DRUGS),
    ("pblue", gates::SM_DRUGS),
    ("tummy_tablet", gates::SM_DRUGS),
    ("cureall", gates::SM_DRUGS),
    ("cureall_lesser", gates::SM_DRUGS),
    ("potion_numbness", gates::SM_DRUGS),
    ("potion_strength", gates::SM_DRUGS),
    ("potion_speed", gates::SM_DRUGS),
    ("valium", gates::SM_DRUGS),
    ("took_thorazine", gates::SM_DRUGS),
    ("masked_scent", gates::SM_FOOD_ACTIONS),
    ("stung", gates::SM_FIELD_CONTACT),
    (FERAL_LUCIDITY, gates::SM_TRAIT_SYMPTOMS),
    (
        "arcana_evil_mimic",
        gates::MAGIC_ARCANA_EVIL_MIMIC_STANDALONE,
    ),
];
/// BN derives this effect from the painkiller of a character each turn. It is
/// neither taken nor saved.
const RELIEF: &str = "pkill";
/// BN derives this effect from the sleep debt each turn, in the same way.
const DEBT: &str = "sleep_deprived";
/// BN derives these three effects from the stimulant level each turn.
const STIM: &str = "stim";
const DEPRESSANTS: &str = "depressants";
const STIM_OVERDOSE: &str = "stim_overdose";
/// The wave in which play could first start the imported effects as well.
const FIRST_DOSE: u16 = 2;
const STATS: [&str; 5] = ["str_mod", "dex_mod", "per_mod", "int_mod", "speed_mod"];

#[derive(Debug, Clone, Serialize)]
pub struct ModifierRule {
    pub max_intensity: u16,
    pub(crate) max_duration: u32,
    pub(crate) intensity_period: u32,
    pub(crate) decay_tick: u32,
    pub(crate) decay_step: i16,
    pub(crate) resist_traits: Vec<String>,
    pub(crate) resist_effects: Vec<String>,
    pub(crate) after: Option<(String, u32)>,
    pub(crate) has_symptoms: bool,
    // Included separately in the v0.106 fingerprint. The serialized rule
    // preceding it is part of the v0.101 save format.
    #[serde(skip)]
    pub(crate) symptoms: Vec<SymptomRule>,
    // Only a dose taken in play reads these. They have a fingerprint of
    // their own, so an import from before wave 2 keeps the one it has.
    #[serde(skip)]
    pub(crate) dosing: Dosing,
    #[serde(skip)]
    pub(crate) wave: u16,
    base: [[f64; 2]; 5],
    scaling: [[f64; 2]; 5],
    // Only monster states read these, which have a fingerprint of their own.
    #[serde(skip)]
    fight: Fight,
}

/// `hit_mod` and `dodge_mod`, base and per level.
#[derive(Debug, Clone, Copy, Default, Serialize)]
pub(crate) struct Fight {
    base: [f64; 2],
    scaling: [f64; 2],
}

impl Fight {
    fn load(raw: &Value) -> Result<Self> {
        let read = |table: &str| -> Result<[f64; 2]> {
            let mut values = [0.; 2];
            for (value, name) in values.iter_mut().zip(["hit_mod", "dodge_mod"]) {
                if let Some(column) = raw[table].get(name) {
                    let amount = column[0].as_f64().context("non-numeric effect modifier")?;
                    ensure!(amount.abs() <= 10_000., "excessive effect modifier");
                    *value = amount;
                }
            }
            Ok(values)
        };
        Ok(Self {
            base: read("base_mods")?,
            scaling: read("scaling_mods")?,
        })
    }
}

/// How an effect starts, grows and gets along with the others.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct Dosing {
    /// Share of a repeated dose that lengthens the effect. BN lets a mod
    /// name a negative one, which shortens it.
    percent: i32,
    /// Levels that a repeated dose without a level of its own adds.
    step: i16,
    /// A hit on a hand counts for the arm.
    pub(crate) main_part: bool,
    /// Effects that this one ends.
    pub(crate) removes: Vec<String>,
    /// Effects that cannot start next to this one.
    blocks: Vec<String>,
    /// What the first dose does at once.
    pub(crate) onset: Vec<SymptomRule>,
}

impl Dosing {
    /// Releases before wave 2 did not read these members. One that cannot be
    /// read keeps its default, so a mod does not stop an old campaign.
    fn load(raw: &Value) -> (Self, Vec<anyhow::Error>) {
        let mut faults = Vec::new();
        let list = |key: &str| names(raw, key);
        let percent = raw.get("dur_add_perc").map_or(Ok(100), i32::deserialize);
        let percent = percent.context("invalid effect duration share");
        let percent = tolerate(percent, 100, &mut faults);
        if percent < 0 {
            faults.push(anyhow::anyhow!("negative effect duration share"));
        }
        let step = raw.get("int_add_val").map_or(Ok(0), i16::deserialize);
        let step = step.context("invalid effect intensity step");
        let dosing = Self {
            percent,
            step: tolerate(step, 0, &mut faults),
            main_part: raw["main_parts_only"] == true,
            removes: tolerate(list("removes_effects"), Vec::new(), &mut faults),
            blocks: tolerate(list("blocks_effects"), Vec::new(), &mut faults),
            onset: tolerate(SymptomRule::onset(raw), Vec::new(), &mut faults),
        };
        (dosing, faults)
    }

    /// BN also refuses what the effect would remove a turn later.
    pub(crate) fn refuses(&self, id: &str) -> bool {
        self.removes.iter().chain(&self.blocks).any(|x| x == id)
    }
}

fn tolerate<T>(read: Result<T>, or: T, faults: &mut Vec<anyhow::Error>) -> T {
    read.unwrap_or_else(|e| {
        faults.push(e);
        or
    })
}

fn names(raw: &Value, key: &str) -> Result<Vec<String>> {
    Ok(raw
        .get(key)
        .map(|v| serde_json::from_value(v.clone()))
        .transpose()?
        .unwrap_or_default())
}

pub(super) fn seconds(raw: &Value) -> Result<u32> {
    let n = raw
        .as_i64()
        .or_else(|| super::duration(raw))
        .context("invalid effect duration")?;
    u32::try_from(n).context("effect duration out of range")
}

fn columns(raw: &Value) -> Result<[[f64; 2]; 5]> {
    let mut pairs = [[0.; 2]; 5];
    for (i, name) in STATS.iter().enumerate() {
        let Some(column) = raw.get(*name) else {
            continue;
        };
        let values = column.as_array().context("invalid effect modifier")?;
        ensure!(
            (1..=2).contains(&values.len()),
            "expected one or two values for {name}"
        );
        for (index, value) in values.iter().enumerate() {
            let amount = value.as_f64().context("non-numeric effect modifier")?;
            ensure!(amount.abs() <= 10_000., "excessive effect modifier");
            pairs[i][index] = amount;
        }
        if values.len() == 1 {
            pairs[i][1] = pairs[i][0];
        }
    }
    Ok(pairs)
}

impl ModifierRule {
    pub(super) fn load(
        table: &mut BTreeMap<String, Self>,
        raw: &Value,
        tolerated: &mut Vec<String>,
    ) -> Result<()> {
        match Self::read(table, raw, tolerated) {
            // Releases before wave 2 did not look into the rows that only play
            // can start, so a mod is not refused for one of them.
            Err(e) => match raw["id"].as_str().filter(|id| !IDS.contains(id)) {
                Some(id) => {
                    table.remove(id);
                    tolerated.push(format!("effect {id}: {e:#}"));
                    Ok(())
                }
                None => Err(e),
            },
            ok => ok,
        }
    }

    fn read(
        table: &mut BTreeMap<String, Self>,
        raw: &Value,
        tolerated: &mut Vec<String>,
    ) -> Result<()> {
        let Some(id) = raw["id"].as_str() else {
            return Ok(());
        };
        // An emote only displays a status. Never copy the symptoms of the
        // condition it depicts. BN's 999999-day maximum exceeds u32 seconds.
        let emote = id.ends_with("_emote") && Catalog::EMOTES.contains(&id);
        let raw = if emote { &Value::Null } else { raw };
        let played = PLAYED.iter().find(|row| row.0 == id).map(|row| row.1);
        let pseudo = matches!(id, RELIEF | DEBT | STIM | DEPRESSANTS | STIM_OVERDOSE);
        let known = id == RELIEF || IDS.contains(&id);
        let played = played
            .or_else(|| emote.then_some(gates::NPC_DIALOGUE_UI))
            .or_else(|| (id == DEBT).then_some(gates::SM_SLEEP))
            .or_else(|| {
                matches!(id, STIM | DEPRESSANTS | STIM_OVERDOSE).then_some(gates::SM_DRUGS)
            });
        let Some(wave) = played.or_else(|| known.then_some(FIRST_DOSE)) else {
            return Ok(());
        };
        if raw["permanent"] == true && !pseudo && id != "darkness" {
            table.remove(id);
            return Ok(());
        }
        let max_intensity = raw
            .get("max_intensity")
            .map_or(Ok(1), |v| serde_json::from_value::<u16>(v.clone()))?;
        ensure!(
            (1..=1000).contains(&max_intensity),
            "invalid maximum effect intensity"
        );
        let duration = |key: &str| raw.get(key).map_or(Ok(0), seconds);
        let after = raw["effects_on_remove"]
            .as_array()
            .and_then(|a| a.first())
            .filter(|e| {
                id == "adrenaline" && e["effect_type"] == "adrenaline_comedown"
                    || id == "fungal_rage" && e["effect_type"] == "shakes"
            })
            .map(|e| {
                let next = if id == "adrenaline" {
                    "adrenaline_comedown"
                } else {
                    "shakes"
                };
                seconds(&e["duration"]).map(|n| (next.to_owned(), n))
            })
            .transpose()?;
        let has_symptoms = ["base_mods", "scaling_mods"].iter().any(|name| {
            raw[*name]
                .as_object()
                .is_some_and(|obj| obj.keys().any(|key| !STATS.contains(&key.as_str())))
        });
        let (dosing, faults) = Dosing::load(raw);
        tolerated.extend(faults.iter().map(|e| format!("effect {id}: {e:#}")));
        table.insert(
            id.into(),
            Self {
                max_intensity,
                max_duration: duration("max_duration")?,
                intensity_period: duration("int_dur_factor")?,
                decay_tick: duration("int_decay_tick")?,
                decay_step: raw
                    .get("int_decay_step")
                    .map_or(Ok(-1), |v| serde_json::from_value(v.clone()))?,
                resist_traits: names(raw, "resist_traits")?,
                resist_effects: names(raw, "resist_effects")?,
                after,
                has_symptoms,
                symptoms: SymptomRule::load(raw)?,
                dosing,
                wave,
                base: columns(&raw["base_mods"])?,
                scaling: columns(&raw["scaling_mods"])?,
                fight: Fight::load(raw)?,
            },
        );
        Ok(())
    }

    /// Strength, dexterity, perception, intelligence and speed, in that order.
    /// As in effect::get_mod, truncate the sum once per effect and attribute.
    pub fn values(&self, intensity: u16, reduced: bool) -> [i32; 5] {
        let column = usize::from(reduced);
        let count = f64::from(intensity.clamp(1, self.max_intensity) - 1);
        std::array::from_fn(|index| {
            (self.base[index][column] + self.scaling[index][column] * count) as i32
        })
    }

    pub(crate) fn fight(&self) -> Fight {
        self.fight
    }

    /// Hit and dodge, truncated as [`Self::values`].
    pub(crate) fn fight_values(&self, intensity: u16) -> [i32; 2] {
        let count = f64::from(intensity.clamp(1, self.max_intensity) - 1);
        std::array::from_fn(|i| (self.fight.base[i] + self.fight.scaling[i] * count) as i32)
    }

    /// The seconds and the level after a dose. `prior` holds what is left of
    /// an earlier one. A zero `level` leaves the choice to the effect.
    pub(crate) fn dose(&self, prior: Option<(u32, u16)>, seconds: u32, level: u16) -> (u32, u16) {
        let added = match prior {
            Some(_) => i64::from(seconds) * i64::from(self.dosing.percent) / 100,
            None => i64::from(seconds),
        };
        let cap = match self.max_duration {
            0 => i32::MAX as u32,
            cap => cap,
        };
        let left = prior.map_or(0, |(left, _)| i64::from(left));
        // A dose that shortens the effect lets it end with the next turn.
        let least = i64::from(added < 0);
        let seconds = (left + added).clamp(least, i64::from(cap)) as u32;
        let level = match prior {
            _ if self.intensity_period > 0 => i64::from(seconds / self.intensity_period) + 1,
            Some((_, old)) if level == 0 => i64::from(old) + i64::from(self.dosing.step),
            _ => i64::from(level),
        };
        (
            seconds,
            level.clamp(1, i64::from(self.max_intensity)) as u16,
        )
    }
}

impl Catalog {
    /// In data/json/effects.json order. Positions are also the stable row
    /// numbers saved for the chat menu. Missing definitions stay unavailable.
    pub const EMOTES: &'static [&'static str] = &[
        "dazed_emote",
        "high_emote",
        "drunk_emote",
        "evil_emote",
        "heart_emote",
        "nausea_emote",
        "shrieking_emote",
        "winded_emote",
        "tired_emote",
        "bleed_emote",
        "downed_emote",
        "poison_emote",
        "bouldering_emote",
        "hot_emote",
        "cold_emote",
        "glowing_emote",
        "blue_aura_emote",
        "glare_emote",
        "teargas_emote",
        "playing_instrument_emote",
        "visuals_emote",
    ];

    pub fn has_emote(&self, id: &str) -> bool {
        id.ends_with("_emote") && self.effect_rule(id).is_some()
    }

    /// The rule of an effect that a BN save can bring.
    pub fn modifier_rule(&self, id: &str) -> Option<&ModifierRule> {
        self.status.get(id).filter(|_| IDS.contains(&id))
    }

    pub fn modifier_rules(&self) -> impl ExactSizeIterator<Item = (&str, &ModifierRule)> {
        let rules = self.status.iter().map(|(id, r)| (id.as_str(), r));
        let imported: Vec<_> = rules.filter(|(id, _)| IDS.contains(id)).collect();
        imported.into_iter()
    }

    /// The rule of any effect the survivor can have.
    pub(crate) fn effect_rule(&self, id: &str) -> Option<&ModifierRule> {
        self.status
            .get(id)
            .filter(|_| !matches!(id, RELIEF | DEBT | STIM | DEPRESSANTS | STIM_OVERDOSE))
    }

    /// Which dormant BN effects become active doses on import. Lucidity is
    /// granted at character creation only. Existing imports keep their timer
    /// and the warning that it has no behaviour.
    pub(crate) fn imported_effect_rule(&self, id: &str) -> Option<&ModifierRule> {
        self.effect_rule(id)
            .filter(|_| id != FERAL_LUCIDITY && id != "emp" && !id.ends_with("_emote"))
    }

    /// The penalties of sleep debt.
    pub(crate) fn deprivation_rule(&self) -> Option<(&str, &ModifierRule)> {
        self.status.get(DEBT).map(|rule| (DEBT, rule))
    }

    /// A pseudo effect derived from a numeric body value (painkiller, stimulant).
    pub(crate) fn pseudo_effect(&self, id: &str, value: u16) -> Option<(&str, &ModifierRule, u16)> {
        let (key, rule) = self.status.get_key_value(id).filter(|_| value > 0)?;
        let (_, level) = rule.dose(None, value.into(), 1);
        Some((key.as_str(), rule, level))
    }

    /// The effect of a painkiller value with its level, which numbs the
    /// survivor a little.
    pub(crate) fn relief(&self, painkiller: u16) -> Option<(&str, &ModifierRule, u16)> {
        self.pseudo_effect(RELIEF, painkiller)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rule(id: &str, fields: Value) -> ModifierRule {
        let mut raw = fields;
        raw["id"] = json!(id);
        let mut table = BTreeMap::new();
        ModifierRule::load(&mut table, &raw, &mut Vec::new()).unwrap();
        table.remove(id).unwrap()
    }

    /// BN lets each effect say how a repeated dose counts. Read every field
    /// from a row like the ones in effects.json and add doses to it by hand.
    #[test]
    fn a_row_says_how_doses_add_up() {
        let step = rule(
            "dazed",
            json!({"int_add_val": 2, "max_intensity": 4, "max_duration": "10 m"}),
        );
        assert_eq!(step.dose(None, 240, 0), (240, 1));
        assert_eq!(step.dose(Some((240, 1)), 240, 0), (480, 3));
        assert_eq!(step.dose(Some((480, 3)), 240, 0), (600, 4));
        assert_eq!(step.dose(Some((480, 3)), 240, 2), (600, 2));
        let share = rule("zapped", json!({"dur_add_perc": 20, "max_duration": 2}));
        assert_eq!(share.dose(Some((1, 1)), 2, 0), (1, 1));
        assert_eq!(share.dose(Some((1, 1)), 5, 0), (2, 1));
        let timed = rule("drunk", json!({"int_dur_factor": 6000, "max_intensity": 5}));
        assert_eq!(timed.dose(None, 5400, 4), (5400, 1));
        assert_eq!(timed.dose(Some((5400, 1)), 5400, 4), (10800, 2));
        // Without a limit of its own an effect stops where BN's clock does.
        assert_eq!(
            timed.dose(Some((i32::MAX as u32, 5)), 9, 0),
            (i32::MAX as u32, 5)
        );
    }

    /// Defaults matter as much as fields: a plain row adds the whole dose,
    /// keeps its level, gets along with everything and starts quietly.
    #[test]
    fn a_plain_row_keeps_the_defaults() {
        let plain = rule("glare", json!({"max_intensity": 3}));
        assert_eq!(plain.dose(Some((5, 2)), 7, 0), (12, 2));
        assert!(!plain.dosing.main_part && plain.dosing.onset.is_empty());
        assert!(!plain.dosing.refuses("poison"));
        let shield = rule(
            "jetinjector",
            json!({"removes_effects": ["poison"], "blocks_effects": ["dazed"]}),
        );
        assert!(shield.dosing.refuses("poison") && shield.dosing.refuses("dazed"));
        assert_eq!(shield.dosing.removes, ["poison"]);
        for odd in [json!({"dur_add_perc": -100}), json!({"int_add_val": "2"})] {
            let mut raw = odd;
            raw["id"] = json!("dazed");
            let (mut table, mut tolerated) = (BTreeMap::new(), Vec::new());
            ModifierRule::load(&mut table, &raw, &mut tolerated).unwrap();
            assert_eq!(tolerated.len(), 1, "{raw}: {tolerated:?}");
        }
        let share = rule("dazed", json!({"dur_add_perc": -100}));
        assert_eq!(share.dose(Some((5, 1)), 9, 0).0, 1);
        // An effect that only play starts is left out when its row is broken.
        // One that a save can bring keeps the refusal of earlier releases.
        let broken = |id: &str| json!({"id": id, "max_intensity": 0});
        let (mut table, mut tolerated) = (BTreeMap::new(), Vec::new());
        ModifierRule::load(&mut table, &broken("pkill1"), &mut tolerated).unwrap();
        assert!(table.is_empty() && tolerated.len() == 1);
        assert!(ModifierRule::load(&mut table, &broken("dazed"), &mut tolerated).is_err());
    }

    /// A BN save must bring exactly what it brought before this list grew.
    /// Load a new effect and check that only the play side can see it.
    #[test]
    fn played_effects_stay_out_of_the_import() {
        let mut seen = std::collections::BTreeSet::new();
        for (id, wave) in PLAYED {
            assert!(seen.insert(*id), "duplicate PLAYED entry: {id}");
            assert!(!IDS.contains(id), "{id}");
            assert_eq!(rule(id, json!({})).wave, *wave);
        }
        assert_eq!(rule("dazed", json!({})).wave, FIRST_DOSE);
        let bn = crate::catalog::checkout::data();
        assert_eq!(
            bn.effect_rule("mutating").map(|r| r.wave),
            Some(gates::SM_VITAMINS)
        );
        assert_eq!(
            bn.effect_rule("darkness").map(|r| r.wave),
            Some(gates::COMBAT_BOSS_POWERS)
        );
        assert!(bn.modifier_rule("mutating").is_none());
        assert!(bn.modifier_rule("darkness").is_none());
    }
}
