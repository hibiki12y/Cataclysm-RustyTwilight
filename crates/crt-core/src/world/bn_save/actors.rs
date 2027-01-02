//! Creature::store groups each effect under its legacy body-part index.
//! Durations are in turns. Bites and infections count up, dressings and
//! bleeding count down. Never subtract start_turn from the saved duration.
use super::effects::SurvivorEffects;
use super::modifiers::Modifiers;
use super::{BnSave, BodyPart, Catalog, Player, World};
use crate::character::Ledger;
use crate::world::survivor_effects::Dormant;
use crate::world::tactics::CombatCondition;
use crate::world::{gates, rules::Wave};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub(in crate::world) const BODY: [&str; 13] = [
    "torso", "head", "eyes", "mouth", "arm_l", "arm_r", "hand_l", "hand_r", "leg_l", "leg_r",
    "foot_l", "foot_r", "num_bp",
];

#[derive(Deserialize)]
struct SavedEffect {
    eff_type: String,
    bp: Value,
    duration: i32,
    intensity: u16,
    #[serde(default)]
    permanent: bool,
}

pub(super) fn effects(
    table: &Value,
    visit: impl FnMut(&str, &str, u32, u16, bool) -> Result<()>,
) -> Result<()> {
    read_effects(table, false, visit)
}

pub(super) fn read_effects(
    table: &Value,
    survivor: bool,
    mut visit: impl FnMut(&str, &str, u32, u16, bool) -> Result<()>,
) -> Result<()> {
    if table.is_null() {
        return Ok(());
    }
    let table = table.as_object().context("invalid BN effects")?;
    ensure!(table.len() <= 1024, "too many BN effects");
    for (id, rows) in table {
        let rows = rows.as_object().context("invalid BN effect table")?;
        ensure!(
            rows.len() <= BODY.len() && !id.is_empty() && id.len() <= 256,
            "invalid BN effect id or count"
        );
        for (key, record) in rows {
            let index = key.parse::<usize>().context("invalid BN body key")?;
            let name = *BODY.get(index).context("invalid BN body index")?;
            let row: SavedEffect =
                serde_json::from_value(record.clone()).context("invalid BN effect")?;
            ensure!(
                index.to_string() == *key
                    && row.eff_type == *id
                    && (row.bp.as_str() == Some(name) || row.bp.as_u64() == Some(index as u64)),
                "BN effect identity mismatch"
            );
            ensure!(
                row.duration >= 0
                    || !(crate::catalog::status::IDS.contains(&id.as_str())
                        || matches!(
                            id.as_str(),
                            "webbed"
                                | "well_fed"
                                | "pet_bonding"
                                | "ai_waiting"
                                | "tied"
                                | "leashed"
                                | "led_by_leash"
                                | "pet_wont_follow"
                                | "docile"
                                | "has_bag"
                                | "monster_armor"
                                | "blind"
                                | "invisibility"
                                | "fungus"
                                | "badpoison"
                                | "sap"
                                | "onfire"
                                | "corroding"
                                | "foodpoison"
                                | "tapeworm"
                                | "bloodworms"
                                | "brainworms"
                                | "paincysts"
                                | "nausea"
                                | "cough_suppress"
                                | "recover"
                                | "weak_antibiotic"
                                | "antibiotic"
                                | "strong_antibiotic"
                        )),
                "invalid BN effect duration"
            );
            // BN keeps a row through its zero-duration turn, in which the
            // effect acts once more. A missing row means the effect has
            // already been removed. Sap has a clock of its own, which ends
            // at zero.
            let last_turn = id == "onfire"
                || !survivor && matches!(id.as_str(), "paralyzepoison" | "slimed" | "corroding")
                || survivor && id != "sap" && crate::catalog::status::IDS.contains(&id.as_str());
            // A broken limb has a permanent effect without a clock of its own.
            let broken = survivor && id == "disabled";
            if row.duration > 0 || broken && row.duration == 0 || !row.permanent && last_turn {
                ensure!(row.intensity > 0, "invalid BN effect intensity");
                visit(id, name, row.duration as u32, row.intensity, row.permanent)?;
            }
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Bleed,
    Bite,
    Infected,
    Bandaged,
    Disinfected,
    Broken,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Wound {
    kind: Kind,
    part: BodyPart,
    seconds: u32,
    intensity: u16,
    /// HP that BN's dressing still has to heal, on the BN scale.
    #[serde(default, skip_serializing_if = "is_zero")]
    damage: u32,
}

fn is_zero(value: &u32) -> bool {
    *value == 0
}

/// Fold BN sub-parts into CRT's six main body-part health pools during wound import.
fn wound_part(bp: &str) -> Option<BodyPart> {
    match bp {
        "eyes" | "mouth" => Some(BodyPart::Head),
        "hand_l" => Some(BodyPart::ArmL),
        "hand_r" => Some(BodyPart::ArmR),
        "foot_l" => Some(BodyPart::LegL),
        "foot_r" => Some(BodyPart::LegR),
        _ => BodyPart::from_id(bp).map(BodyPart::main),
    }
}

fn wound_slot(kind: Kind) -> u8 {
    match kind {
        Kind::Bleed => 1,
        Kind::Bite | Kind::Infected => 2,
        Kind::Bandaged => 4,
        Kind::Disinfected => 8,
        Kind::Broken => 16,
    }
}

/// Merge two wounds mapped to the same main body-part slot, preferring
/// `Infected` over `Bite` and retaining the stronger intensity, duration,
/// and dressing healing counter otherwise.
fn merge_wound(existing: &mut Wound, incoming: Wound) {
    match (existing.kind, incoming.kind) {
        (Kind::Bite, Kind::Infected) => *existing = incoming,
        (Kind::Infected, Kind::Bite) => {}
        _ => {
            existing.seconds = existing.seconds.max(incoming.seconds);
            existing.intensity = existing.intensity.max(incoming.intensity);
            existing.damage = existing.damage.max(incoming.damage);
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Actors {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) effects: Option<SurvivorEffects>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    modifiers: Option<Modifiers>,
    wounds: Vec<Wound>,
    conditions: BTreeMap<CombatCondition, u16>,
    exercise: BTreeMap<String, u32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    recovery: BTreeMap<String, u8>,
    #[serde(
        default,
        deserialize_with = "crate::character::Training::read_disabled",
        skip_serializing_if = "BTreeSet::is_empty"
    )]
    disabled_training: BTreeSet<String>,
    focus: u16,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    fungicide_morale: Option<crate::character::FungicideMorale>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pet_play_morale: Option<crate::character::PetPlayMorale>,
    /// Every mood entry from wave 2 on. The two fields above then stay empty.
    #[serde(default, skip_serializing_if = "Ledger::is_empty")]
    ledger: Ledger,
    /// Effects without any behaviour, from the rules of B_SURVIVOR_EFFECTS.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    dormant: Vec<Dormant>,
    /// The meals of the last days, from the release of the diet rules on.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    meals: Option<crate::world::consumption::history::History>,
}

impl Actors {
    pub(super) fn read(
        player: &Player,
        turn: u32,
        data: &Catalog,
        native_world: bool,
        warnings: &mut BTreeSet<String>,
    ) -> Result<Self> {
        use CombatCondition::*;
        let mut result = Self {
            effects: None,
            modifiers: None,
            wounds: vec![],
            conditions: BTreeMap::new(),
            exercise: BTreeMap::new(),
            recovery: BTreeMap::new(),
            disabled_training: BTreeSet::new(),
            fungicide_morale: None,
            pet_play_morale: None,
            ledger: Ledger::default(),
            dormant: Vec::new(),
            meals: crate::world::consumption::history::History::read(
                &player.consumption_history,
                turn,
                data,
                warnings,
            )?,
            focus: player.focus_pool.unwrap_or(100).clamp(1, 400) as u16,
        };
        if player.focus_pool.is_some_and(|f| !(1..=400).contains(&f)) {
            warnings.insert("Focus limited to the CRT range.".into());
        }
        ensure!(player.skills.len() <= 4096, "too many BN skills");
        for (id, skill) in &player.skills {
            if let Some(enabled) = skill.get("istraining") {
                if !bool::deserialize(enabled).context("invalid BN skill training switch")? {
                    result.disabled_training.insert(id.clone());
                }
            }
            // savegame_json.cpp normalizes a missing or stale peak to the
            // current level. Numeric legacy skills have no extra history.
            if let Some(peak) = skill.get("highestlevel") {
                let level = u8::deserialize(&skill["level"]).context("invalid BN skill level")?;
                let peak = i32::deserialize(peak).context("invalid BN highest skill level")?;
                if peak > i32::from(level) {
                    ensure!(peak <= 10, "unsupported BN highest skill level");
                    result.recovery.insert(id.clone(), peak as u8);
                }
            }
            if let Some(amount) = skill.get("exercise") {
                let amount =
                    serde_json::from_value::<u32>(amount.clone()).context("invalid BN exercise")?;
                if amount > 0 {
                    result.exercise.insert(id.clone(), amount);
                }
            }
        }
        let inborn = |id: &str| {
            let has = player.traits.contains(id) || player.mutations.contains_key(id);
            has && data.mutation(id).is_some()
        };
        // A fresh import plays by the current rules.
        let keep_dormant = Wave::CURRENT.reaches(gates::B_SURVIVOR_EFFECTS);
        let mut ledger = Ledger::read(&player.morale, data, inborn, warnings)?;
        let mut modifiers = Modifiers::default();
        let mut imported = SurvivorEffects::new(player.healthy, turn, warnings)?;
        let mut asleep = false;
        read_effects(
            &player.effects,
            true,
            |id, bp, mut seconds, intensity, permanent| {
                if id == "riding" {
                    // A world import verifies the original active_monsters index separately.
                    ensure!(bp == "num_bp" && intensity == 1, "invalid BN riding effect");
                    return Ok(());
                }
                if id == "alarm_clock" {
                    if bp == "num_bp" && !permanent && intensity == 1 {
                        imported.alarm_seconds = Some(seconds);
                    } else {
                        warnings.insert("Unsupported temporary effects were omitted.".into());
                    }
                    return Ok(());
                }
                if matches!(
                    id,
                    "sleep_deprived" | "recently_coughed" | "slept_through_alarm"
                ) {
                    return Ok(());
                }
                if id == "sleep" {
                    asleep = true;
                    warnings.insert("The survivor was asleep in BN and wakes up.".into());
                    return Ok(());
                }
                // The mood is only one part of most effects, so the checks
                // below still see all but the two that do nothing else.
                let mood = !permanent && ledger.read_effect(id, seconds, intensity, data);
                if mood && data.effect_mood(id).is_none() {
                    return Ok(());
                }
                if imported.read(id, bp, seconds, intensity, permanent, warnings)? {
                    return Ok(());
                }
                // A native sap coating shares its clock with later glob hits.
                // Survivor-only imports still use the generic stat modifier.
                if let Some(rule) = data
                    .modifier_rule(id)
                    .filter(|_| !(permanent || native_world && id == "sap"))
                {
                    modifiers.push(id, bp, seconds, intensity);
                    if rule.has_symptoms && rule.symptoms.is_empty() {
                        warnings.insert("Some timed effects have additional behavior outside the supported modifier and symptom rules.".into());
                    }
                    return Ok(());
                }
                let kind = match id {
                    "bleed" => Some(Kind::Bleed),
                    "bite" => Some(Kind::Bite),
                    "infected" => Some(Kind::Infected),
                    "bandaged" => Some(Kind::Bandaged),
                    "disinfected" => Some(Kind::Disinfected),
                    // BN breaks limbs only.
                    "disabled" if !matches!(bp, "torso" | "head" | "eyes" | "mouth") => {
                        Some(Kind::Broken)
                    }
                    _ => None,
                };
                if let (Some(kind), Some(part)) = (kind, wound_part(bp)) {
                    let mut damage = 0;
                    if matches!(kind, Kind::Bandaged | Kind::Disinfected) {
                        let disinfect = matches!(kind, Kind::Disinfected);
                        data.injury_rules()
                            .treatment()
                            .context("missing BN dressing rules")?;
                        let health = player.body.get(part.id());
                        let raw = health.and_then(|h| {
                            if disinfect {
                                h.damage_disinfected
                            } else {
                                h.damage_bandaged
                            }
                        });
                        damage = raw.unwrap_or(0).clamp(0, i64::from(u32::MAX)) as u32;
                        let max = data.dressing_rules().max_seconds(disinfect);
                        if seconds > max {
                            seconds = max;
                            warnings.insert(
                                "Strong dressings were limited to the CRT treatment duration."
                                    .into(),
                            );
                        }
                    }
                    if matches!(kind, Kind::Bleed) {
                        let rules = data.injury_rules();
                        ensure!(
                            intensity <= u16::from(rules.bleed_max_intensity)
                                && (rules.bleed_max_seconds == 0
                                    || seconds <= rules.bleed_max_seconds),
                            "invalid BN bleeding"
                        );
                    }
                    let incoming = Wound {
                        kind,
                        part,
                        seconds,
                        intensity,
                        damage,
                    };
                    let slot = wound_slot(incoming.kind);
                    if let Some(existing) = result
                        .wounds
                        .iter_mut()
                        .find(|w| w.part == incoming.part && wound_slot(w.kind) == slot)
                    {
                        merge_wound(existing, incoming);
                    } else {
                        result.wounds.push(incoming);
                    }
                } else {
                    let condition = match id {
                        "downed" => Some(Downed),
                        "stunned" => Some(Dazed),
                        "poison" => Some(Poisoned),
                        "badpoison" => Some(BadlyPoisoned),
                        "venom_weaken" => Some(Weakened),
                        "bouldering" => Some(Unsteady),
                        "boomered" => Some(Blinded),
                        "glowing" => Some(Glowing),
                        "sap" if native_world => Some(Sapped),
                        _ => None,
                    };
                    if let Some(condition) = condition.filter(|_| !permanent) {
                        let spasms = Wave::CURRENT.reaches(gates::SM_BIONIC_SURVIVAL);
                        let max = condition
                            .max_seconds(data, native_world)
                            .max(condition.burst_seconds())
                            .max(if spasms { condition.spasm_seconds() } else { 0 });
                        if max > 0 {
                            if seconds > u32::from(max) {
                                warnings.insert(
                                    "Some combat effects were shortened to their CRT limits."
                                        .into(),
                                );
                            }
                            let time = result.conditions.entry(condition).or_default();
                            *time = (*time).max(seconds.min(u32::from(max)) as u16);
                            return Ok(());
                        }
                    }
                    if keep_dormant
                        && Dormant::plain_id(id)
                        && Dormant::defined(data, id)
                        && !Dormant::thermal(id)
                    {
                        // The mood ledger plays a drug's mood, while its
                        // symptom rules still need the effect row.
                        let played = data.imported_effect_rule(id).is_some();
                        if (!mood || played) && !Dormant::derived(id) {
                            let kind = data.effect_type(id);
                            result.dormant.push(Dormant {
                                id: id.into(),
                                part: bp.into(),
                                intensity,
                                seconds,
                                permanent: permanent || kind.is_some_and(|k| k.permanent),
                            });
                            // Play can start some of these, so CRT acts on them.
                            if permanent || !played {
                                warnings.insert(
                                    "Some effects are kept without their behaviour.".into(),
                                );
                            }
                        }
                    } else {
                        warnings.insert("Unsupported temporary effects were omitted.".into());
                    }
                }
                Ok(())
            },
        )?;
        // CRT wakes an imported sleeper, and BN's Character::wake_up clears the alarm.
        if asleep {
            imported.alarm_seconds = None;
        }
        result.effects = Some(imported);
        result
            .dormant
            .sort_unstable_by(|a, b| (&a.id, &a.part).cmp(&(&b.id, &b.part)));
        ledger.check_effects(&player.morale, warnings);
        result.ledger = ledger;
        result.modifiers = Some(modifiers.finish(turn, data, player.pkill, player.healthy_mod)?);
        Ok(result)
    }

    pub(super) fn validate(&self, save: &BnSave) -> Result<()> {
        if let Some(seconds) = self.effects.and_then(|e| e.alarm_seconds) {
            ensure!(
                save.in_wave(gates::UI_CLOCK_ALARM) && (1..=i32::MAX as u32).contains(&seconds),
                "invalid imported BN alarm"
            );
        }
        ensure!(
            self.meals.is_none() || save.in_wave(crate::world::gates::SM_DIET),
            "a food record needs the diet rules"
        );
        if let Some(start) = &self.modifiers {
            ensure!(
                save.includes_disease_progression(),
                "missing native effect state"
            );
            ensure!(
                !start.includes_symptoms() || save.includes_parasites(),
                "missing native symptom timers"
            );
            start.validate(save.turn, save.in_wave(2))?;
        }
        if let Some(change) = self.effects.and_then(|e| e.rider_change) {
            ensure!(
                save.valid_rider_change(change),
                "invalid BN riding transition"
            );
        }
        ensure!(
            if save.in_wave(2) {
                self.fungicide_morale.is_none() && self.pet_play_morale.is_none()
            } else {
                self.ledger.is_empty()
            },
            "BN mood entries need the rules of wave 2"
        );
        self.ledger.validate()?;
        ensure!(
            self.dormant.is_empty()
                || save.in_wave(gates::B_SURVIVOR_EFFECTS)
                    && self.modifiers.is_some()
                    && Dormant::valid_list(&self.dormant),
            "invalid BN effects without behaviour"
        );
        let profile = save.profile();
        ensure!(
            self.effects.map_or(true, |e| e.valid(save.turn))
                && (1..=400).contains(&self.focus)
                && self.fungicide_morale.map_or(true, |t| t.valid())
                && self.pet_play_morale.map_or(true, |p| p.valid())
                && self.disabled_training.iter().all(|id| {
                    !id.trim().is_empty() && id.len() <= 128 && !id.chars().any(char::is_control)
                })
                && self.recovery.len() <= 4096
                && self.recovery.iter().all(|(id, &peak)| {
                    !id.trim().is_empty()
                        && id.len() <= 128
                        && !id.chars().any(char::is_control)
                        && peak <= 10
                        && profile.skills.get(id).copied().unwrap_or(0) < peak
                })
                && self.exercise.len() <= 4096
                && self.exercise.iter().all(|(id, n)| {
                    let level = profile.skills.get(id).copied().unwrap_or(0);
                    !id.is_empty()
                        && id.len() <= 128
                        && !id.chars().any(char::is_control)
                        && *n > 0
                        && *n < 100 * (1 + u32::from(level)).pow(2)
                })
                && self.conditions.values().all(|n| *n > 0)
                && self.wounds.len() <= 30,
            "invalid imported BN actor state"
        );
        let mut slots = [0_u8; 6];
        for wound in &self.wounds {
            ensure!(
                save.in_wave(gates::SM_TREATMENT)
                    || wound.damage == 0 && !matches!(wound.kind, Kind::Disinfected | Kind::Broken),
                "BN treatment state needs newer rules"
            );
            ensure!(
                wound.damage == 0 || matches!(wound.kind, Kind::Bandaged | Kind::Disinfected),
                "invalid or duplicate imported BN wound"
            );
            let bit = wound_slot(wound.kind);
            let cap = match wound.kind {
                Kind::Bleed => 255,
                Kind::Bite => 2,
                Kind::Infected => 3,
                Kind::Bandaged | Kind::Disinfected => 16,
                Kind::Broken => 1,
            };
            // A broken limb has no clock, and no vital part breaks.
            let first = u32::from(!matches!(wound.kind, Kind::Broken));
            let row = &mut slots[wound.part.main_index()];
            ensure!(
                wound.part.main() == wound.part
                    && *row & bit == 0
                    && (first..=i32::MAX as u32).contains(&wound.seconds)
                    && (!matches!(wound.kind, Kind::Broken) || !wound.part.is_vital())
                    && (1..=cap).contains(&wound.intensity),
                "invalid or duplicate imported BN wound"
            );
            *row |= bit;
        }
        Ok(())
    }

    pub(super) fn apply(&self, world: &mut World<'_>, save: &BnSave) -> Result<()> {
        world.imported_effects = self.effects;
        // As in BN, check for a carried clock at the ring.
        world.restore_alarm(world.imported_alarm_at())?;
        if let Some(start) = &self.modifiers {
            start.apply(world)?;
        }
        world.keep_dormant(&self.dormant)?;
        if let Some(initial) = self.effects.and_then(|e| e.illness) {
            world.enable_disease_progression()?;
            let needs = world.needs.as_mut().expect("enabled");
            needs.health = initial.health;
            needs.sickness_seconds = initial.foodpoison;
            needs.parasites = initial.tapeworm;
            needs.disease = Some(initial.timers);
            if let Some(imported) = initial.parasites {
                world.enable_parasites()?;
                let n = world.needs.as_mut().expect("survival needs");
                let state = n.infestation.as_mut().expect("parasites enabled");
                state.bloodworms = imported.bloodworms;
                state.brainworms = imported.brainworms;
                state.paincysts = imported.paincysts;
                state.nausea_seconds = imported.nausea_seconds;
                state.cough_suppress_seconds = imported.cough_suppress_seconds;
                n.parasites = state.any();
            }
        }
        if world.in_wave(crate::world::gates::SM_DIET) {
            if let Some(meals) = &self.meals {
                meals.check_import(save.turn, world.map.catalog())?;
            }
            world.features.diet = self.meals.clone().map(Box::new);
        }
        world.native_pet_morale = self.pet_play_morale;
        world.enable_training(save.profile())?;
        let training = world.training.as_mut().expect("enabled");
        training.focus = self.focus;
        training.fungicide_morale = self.fungicide_morale;
        if training.has_ledger() {
            self.ledger.check_rules(world.map.catalog())?;
            training.ledger = Some(self.ledger.clone());
        }
        training.practice = self.exercise.clone();
        training.recovery.clone_from(&self.recovery);
        training
            .disabled_training
            .clone_from(&self.disabled_training);
        for id in self.recovery.keys().chain(&self.disabled_training) {
            training.skills.entry(id.clone()).or_default();
        }
        for (skill, points) in &self.exercise {
            training.skills.entry(skill.clone()).or_default();
            training.experience += u64::from(*points);
        }
        training.validate(training)?;
        let injuries = world.injuries.as_mut().expect("equipped");
        for wound in &self.wounds {
            let state = injuries.import_part(wound.part);
            match wound.kind {
                Kind::Bleed => {
                    state.bleeding = wound.intensity;
                    state.bleed_seconds = wound.seconds;
                }
                Kind::Bite | Kind::Infected => {
                    state.bitten = matches!(wound.kind, Kind::Bite);
                    state.infected = !state.bitten;
                    state.wound_seconds = wound.seconds;
                }
                Kind::Bandaged => {
                    state.bandaged = true;
                    state.bandage_seconds = wound.seconds;
                }
                Kind::Disinfected => state.disinfected_seconds = wound.seconds,
                Kind::Broken => state.fractured = true,
            }
        }
        Ok(())
    }
}

impl Actors {
    /// The healing that imported dressings still have to do. It comes after
    /// the mutations, which give each part its final maximum HP.
    pub(super) fn dressing_counters(&self, world: &mut World<'_>, save: &BnSave) {
        let Some(injuries) = world.injuries.as_mut() else {
            return;
        };
        for wound in self.wounds.iter().filter(|w| w.damage > 0) {
            let (_, bn_max) = save.health[wound.part.main_index()];
            let state = injuries.import_part(wound.part);
            let scaled = (u64::from(wound.damage) * u64::from(state.max_hp))
                .div_ceil(u64::from(bn_max.max(1)))
                .min(u64::from(state.max_hp)) as u16;
            match wound.kind {
                Kind::Bandaged if state.bandaged => state.damage_bandaged = scaled,
                Kind::Disinfected if state.disinfected_seconds > 0 => {
                    state.damage_disinfected = scaled;
                }
                _ => {}
            }
        }
    }
}

impl BnSave {
    pub fn includes_native_modifiers(&self) -> bool {
        self.actors.as_ref().is_some_and(|a| a.modifiers.is_some())
    }

    pub fn includes_effect_symptoms(&self) -> bool {
        self.actors
            .as_ref()
            .and_then(|a| a.modifiers.as_ref())
            .is_some_and(Modifiers::includes_symptoms)
    }

    pub fn includes_parasites(&self) -> bool {
        self.actors
            .as_ref()
            .and_then(|a| a.effects?.illness?.parasites)
            .is_some()
    }

    pub fn includes_disease_progression(&self) -> bool {
        self.actors
            .as_ref()
            .and_then(|a| a.effects)
            .is_some_and(|e| e.illness.is_some())
    }

    pub fn includes_imported_effects(&self) -> bool {
        self.actors.as_ref().is_some_and(|a| a.effects.is_some())
    }

    pub fn has_fungicide_morale(&self) -> bool {
        self.actors
            .as_ref()
            .is_some_and(|a| a.fungicide_morale.is_some() || a.ledger.has_fungicide())
    }

    pub(super) fn has_sap(&self) -> bool {
        self.actors
            .as_ref()
            .is_some_and(|a| a.conditions.contains_key(&CombatCondition::Sapped))
    }

    pub fn has_bad_poison(&self) -> bool {
        self.actors
            .as_ref()
            .is_some_and(|a| a.conditions.contains_key(&CombatCondition::BadlyPoisoned))
    }

    pub fn has_fungal_duration(&self) -> bool {
        self.actors
            .as_ref()
            .and_then(|a| a.effects?.fungus_seconds)
            .is_some()
    }

    pub fn has_disabled_training(&self) -> bool {
        self.actors
            .as_ref()
            .is_some_and(|a| !a.disabled_training.is_empty())
    }

    pub fn has_skill_recovery(&self) -> bool {
        self.actors.as_ref().is_some_and(|a| !a.recovery.is_empty())
    }

    pub fn includes_actors(&self) -> bool {
        self.actors.is_some()
    }
    /// Install short-lived attack conditions after the campaign enables their clocks.
    pub fn apply_combat_conditions(&self, world: &mut World<'_>) -> Result<()> {
        if let Some(actors) = &self.actors {
            // The campaign installs its mounted travel rules after importing effects.
            world
                .import_combat_conditions(&actors.conditions, self.includes_native_mount_fear())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::checkout;
    use serde_json::json;

    fn save_text(effects: Value) -> String {
        let body: BTreeMap<&str, Value> = ["head", "torso", "arm_l", "arm_r", "leg_l", "leg_r"]
            .into_iter()
            .map(|part| (part, json!({"hp_cur": 84, "hp_max": 84})))
            .collect();
        let save = json!({
            "turn": 1000,
            "calendar_start": 0,
            "player": {
                "id": 1,
                "name": "Tester",
                "abs_pos": [2400, 2400, 0],
                "str_max": 8,
                "dex_max": 8,
                "int_max": 8,
                "per_max": 8,
                "stamina": 8000,
                "stored_calories": 17500,
                "body": body,
                "effects": effects,
            },
            "active_monsters": []
        });
        format!("# version 30\n{save}\n")
    }

    /// What: simultaneous wounds on `head` and `eyes` (`bleed`, `bite`,
    /// `infected`, `bandaged`, `disinfected`, and mixed `bite`+`infected`) must
    /// merge onto `BodyPart::Head` instead of aborting import. Why: GH-624
    /// rejected valid BN saves with `"invalid or duplicate imported BN wound"`.
    /// How: parse BN v30 saves through `BnSave::parse` and inspect merged wounds.
    #[test]
    fn head_and_eyes_wounds_merge_instead_of_aborting() {
        let data = checkout::data();
        for (id, expected_kind, max_dur, max_int) in [
            ("bleed", Kind::Bleed, 180, 2),
            ("bite", Kind::Bite, 240, 2),
            ("infected", Kind::Infected, 300, 3),
            ("bandaged", Kind::Bandaged, 200, 2),
            ("disinfected", Kind::Disinfected, 220, 2),
        ] {
            let effects = json!({
                id: {
                    "1": {"eff_type": id, "bp": "head", "duration": 180, "intensity": 1},
                    "2": {"eff_type": id, "bp": "eyes", "duration": max_dur, "intensity": max_int},
                }
            });
            let save = BnSave::parse(&save_text(effects), data)
                .unwrap_or_else(|e| panic!("{id} head+eyes failed: {e:#}"));
            let actors = save.actors.unwrap();
            assert_eq!(actors.wounds.len(), 1, "{id}: {:?}", actors.wounds);
            let w = &actors.wounds[0];
            assert_eq!(w.part, BodyPart::Head);
            assert_eq!(
                std::mem::discriminant(&w.kind),
                std::mem::discriminant(&expected_kind)
            );
            assert_eq!(w.seconds, max_dur);
            assert_eq!(w.intensity, max_int);
            assert!(actors.dormant.is_empty(), "{id}: {:?}", actors.dormant);
        }

        // Mixed bite + infected sharing slot bit 2 upgrades to Infected in either order.
        for (head_id, eyes_id) in [("bite", "infected"), ("infected", "bite")] {
            let (head_dur, eyes_dur) = (2000, 500);
            let expected_dur = if head_id == "infected" {
                head_dur
            } else {
                eyes_dur
            };
            let effects = json!({
                head_id: {"1": {"eff_type": head_id, "bp": "head", "duration": head_dur, "intensity": 1}},
                eyes_id: {"2": {"eff_type": eyes_id, "bp": "eyes", "duration": eyes_dur, "intensity": 2}},
            });
            let save = BnSave::parse(&save_text(effects), data).unwrap();
            let actors = save.actors.unwrap();
            assert_eq!(actors.wounds.len(), 1);
            let w = &actors.wounds[0];
            assert_eq!(w.part, BodyPart::Head);
            assert!(matches!(w.kind, Kind::Infected));
            assert_eq!(w.seconds, expected_dur);
        }
    }

    /// What: wounds on `mouth`, `hand_l`, `hand_r`, `foot_l`, and `foot_r`
    /// map to their matching main body parts (`Head`, `ArmL`, `ArmR`, `LegL`,
    /// `LegR`) rather than dropping into inert `dormant` rows, and merge with
    /// wounds on the main part while `validate` still rejects duplicates.
    /// Why: GH-624 silenced active extremity and mouth wounds on BN import.
    /// How: parse BN v30 saves via `BnSave::parse` and test `validate()` directly.
    #[test]
    fn subpart_wounds_map_to_main_limbs_and_validate_stays_strict() {
        let data = checkout::data();
        for (key, bp, expected_part) in [
            ("3", "mouth", BodyPart::Head),
            ("6", "hand_l", BodyPart::ArmL),
            ("7", "hand_r", BodyPart::ArmR),
            ("10", "foot_l", BodyPart::LegL),
            ("11", "foot_r", BodyPart::LegR),
        ] {
            let effects = json!({
                "bleed": {
                    key: {"eff_type": "bleed", "bp": bp, "duration": 300, "intensity": 2}
                }
            });
            let save = BnSave::parse(&save_text(effects), data).unwrap();
            assert!(
                !save
                    .warnings()
                    .iter()
                    .any(|w| w.contains("without their behaviour")),
                "{bp}: {:?}",
                save.warnings()
            );
            let actors = save.actors.unwrap();
            assert!(actors.dormant.is_empty(), "{bp}: {:?}", actors.dormant);
            assert_eq!(actors.wounds.len(), 1, "{bp}: {:?}", actors.wounds);
            assert_eq!(actors.wounds[0].part, expected_part);
            assert_eq!(actors.wounds[0].seconds, 300);
            assert_eq!(actors.wounds[0].intensity, 2);
        }

        // Limb breakage on hand_l maps to ArmL, and arm_l+hand_l bleed merges.
        let effects = json!({
            "bleed": {
                "4": {"eff_type": "bleed", "bp": "arm_l", "duration": 100, "intensity": 1},
                "6": {"eff_type": "bleed", "bp": "hand_l", "duration": 250, "intensity": 3},
            },
            "disabled": {
                "6": {"eff_type": "disabled", "bp": "hand_l", "duration": 0, "intensity": 1, "permanent": true}
            }
        });
        let save = BnSave::parse(&save_text(effects), data).unwrap();
        let actors = save.actors.as_ref().unwrap();
        assert!(actors.dormant.is_empty());
        assert_eq!(actors.wounds.len(), 2);
        let bleed = actors
            .wounds
            .iter()
            .find(|w| matches!(w.kind, Kind::Bleed))
            .unwrap();
        assert_eq!(
            (bleed.part, bleed.seconds, bleed.intensity),
            (BodyPart::ArmL, 250, 3)
        );
        let broken = actors
            .wounds
            .iter()
            .find(|w| matches!(w.kind, Kind::Broken))
            .unwrap();
        assert_eq!(broken.part, BodyPart::ArmL);

        // validate() still rejects malformed/duplicate entries directly.
        let mut dup = save.clone();
        dup.actors.as_mut().unwrap().wounds.push(Wound {
            kind: Kind::Bleed,
            part: BodyPart::ArmL,
            seconds: 100,
            intensity: 1,
            damage: 0,
        });
        let err = dup.actors.as_ref().unwrap().validate(&dup).unwrap_err();
        assert!(err
            .to_string()
            .contains("invalid or duplicate imported BN wound"));

        let mut bad_vital = save;
        bad_vital.actors.as_mut().unwrap().wounds.push(Wound {
            kind: Kind::Broken,
            part: BodyPart::Head,
            seconds: 0,
            intensity: 1,
            damage: 0,
        });
        assert!(bad_vital
            .actors
            .as_ref()
            .unwrap()
            .validate(&bad_vital)
            .is_err());
    }
}
