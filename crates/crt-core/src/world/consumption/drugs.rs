//! Drug consumption (`consume_drug_iuse`), single remedy actions (`iuse.cpp`),
//! prerequisite checks, previews and notes.

use serde::Serialize;

use super::{
    alcohol::{self, Strength, Tolerance},
    remedies::remedy_moves,
    smoking::Smoke,
    Serving,
};
use crate::{
    character::{MoraleGain, MoraleSubject},
    fingerprint::Fingerprint,
    world::{ailments::Dose, gates, Item, World, MOVES_PER_TURN},
    DrugUse, FieldKind, ItemDefinition, Point, UseAction, UseDenial, UseReport, UseRule,
};

const SECOND: u64 = MOVES_PER_TURN as u64;
const HOUR: i32 = 3600;

/// String actions of BN handled by `sm-drugs`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::world) enum Remedy {
    Xanax,
    Prozac,
    Sleep,
    Flumed,
    Flusleep,
    Inhaler,
    Stimpack,
    Alcohol(Strength),
    // The rows from here are in `remedies.rs`.
    Eyedrops,
    Anticonvulsant,
    Thorazine,
    Vaccine,
    Adrenaline,
    JetInjector,
}

impl Remedy {
    pub(in crate::world) fn of(action: &str) -> Option<Self> {
        Some(match action {
            "XANAX" => Self::Xanax,
            "PROZAC" => Self::Prozac,
            "SLEEP" => Self::Sleep,
            "FLUMED" => Self::Flumed,
            "FLUSLEEP" => Self::Flusleep,
            "INHALER" => Self::Inhaler,
            "STIMPACK" => Self::Stimpack,
            "ALCOHOL_WEAK" => Self::Alcohol(Strength::Weak),
            "ALCOHOL" => Self::Alcohol(Strength::Medium),
            "ALCOHOL_STRONG" => Self::Alcohol(Strength::Strong),
            "EYEDROPS" => Self::Eyedrops,
            "ANTICONVULSANT" => Self::Anticonvulsant,
            "THORAZINE" => Self::Thorazine,
            "VACCINE" => Self::Vaccine,
            "ADRENALINE_INJECTOR" => Self::Adrenaline,
            "JET_INJECTOR" => Self::JetInjector,
            _ => return None,
        })
    }

    pub(in crate::world) fn is_tool_action(self) -> bool {
        matches!(self, Self::Inhaler | Self::Stimpack | Self::JetInjector)
    }

    /// Whether campaigns of 0.210.0 could not take it. Their `item_rules` do
    /// not know it.
    fn late(self) -> bool {
        matches!(
            self,
            Self::Eyedrops
                | Self::Anticonvulsant
                | Self::Thorazine
                | Self::Vaccine
                | Self::Adrenaline
                | Self::JetInjector
        )
    }
}

/// Why a drug dose was refused before anything was spent.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DoseDenial {
    Tool(Item),
    Apparatus,
    Charges(Item),
    NoFire,
    Smoking,
}

/// Transient feedback produced by a dose, stimulant tick or burning smoke.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DoseNote {
    Marloss(super::MarlossNote),
    Vitamin(crate::world::VitaminNote),
    Use(crate::world::UseNote),
    TooMuch,
    Hollow,
    Shakes,
    Nausea,
    Spasm,
    Blackout,
    Tired,
    Sleepy,
    Dread,
    Inhaler,
    FinishedSmoke(Item),
    CuffsShock,
    CuffsGrounded,
    CuffsSpark,
    CuffsOpened,
    CuffsSwitchedOff,
    CuffsBionic,
    CuffsPulsed,
    CuffsDrained,
    Artifact(crate::ArtifactNote),
    CuffsClamped,
    CuffsDischarged,
    RadioCarBlocked,
    RadioCarGone,
}

/// Deterministic summary shown before taking a drug, drink or remedy tool.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct DosePreview {
    #[serde(skip)]
    pub needs: Vec<(Item, bool)>,
    pub needs_apparatus: bool,
    pub fire: Option<bool>,
    pub effects: Vec<(String, u32)>,
    pub stimulant: [i32; 2],
    pub drunk: Option<[u16; 2]>,
    pub drunk_seconds: i32,
    pub fields: Vec<FieldKind>,
    pub moves: u32,
    pub overdose_risk: bool,
}

fn field_kind(id: &str) -> Option<FieldKind> {
    match id {
        "fd_cigsmoke" => Some(FieldKind::Cigsmoke),
        "fd_weedsmoke" => Some(FieldKind::Weedsmoke),
        "fd_cracksmoke" => Some(FieldKind::Cracksmoke),
        "fd_methsmoke" => Some(FieldKind::Methsmoke),
        _ => None,
    }
}

fn is_stimboost_addiction(addiction: Option<&str>) -> bool {
    matches!(
        addiction,
        Some("caffeine" | "amphetamine" | "cocaine" | "crack")
    )
}

fn first_action(def: &ItemDefinition, comestible: bool) -> Option<&UseAction> {
    def.uses
        .values()
        .find(|action| !comestible || action.action != "PETFOOD")
}

/// Drug / remedy action for a comestible item.
pub(in crate::world) fn drug_action_of<'a>(
    def: &'a ItemDefinition,
    category: &str,
) -> Option<&'a UseAction> {
    let med = category == "MED";
    let potion = category == "DRINK" && def.flags.contains("NO_INGEST");
    let food_or_drink = matches!(category, "FOOD" | "DRINK");
    if !med && !food_or_drink {
        return None;
    }
    let action = first_action(def, true)?;
    match &action.rule {
        UseRule::Drug(_) if med || potion || food_or_drink => Some(action),
        UseRule::Untyped if (med || food_or_drink) && Remedy::of(&action.action).is_some() => {
            Some(action)
        }
        _ => None,
    }
}

impl<'a> World<'a> {
    pub fn dose_notes(&self) -> &[DoseNote] {
        &self.dose_notes
    }

    pub fn last_dose_refusal(&self) -> Option<(Item, DoseDenial)> {
        self.last_dose_refusal
    }

    pub(in crate::world) fn push_dose_note(&mut self, note: DoseNote) {
        self.dose_notes.push(note);
    }

    /// True if `kind` is a comestible whose first action is a `consume_drug`
    /// or `Remedy` handled by `sm-drugs`.
    pub(in crate::world) fn is_drug_comestible(&self, kind: Item) -> bool {
        if !self.in_wave(gates::SM_DRUGS) || matches!(kind, Item::Bandage) {
            return false;
        }
        let Some(def) = self.item_definition(kind) else {
            return false;
        };
        let Some(details) = self.map.catalog().food_details(kind) else {
            return false;
        };
        if self.medicine(kind).is_some() || self.fungicide(kind) || self.antifungal(kind) {
            return false;
        }
        drug_action_of(def, &details.category).is_some()
    }

    /// `SOURCES` row for `MED` drugs/remedies and `NO_INGEST` `DRINK` potions
    /// that existing `SOURCES` rows do not already expose.
    pub(in crate::world) fn drug_source_stats(&self, kind: Item) -> Option<crate::FoodStats> {
        if matches!(kind, Item::Bandage)
            || self.medicine(kind).is_some()
            || self.fungicide(kind)
            || self.antifungal(kind)
        {
            return None;
        }
        let def = self.item_definition(kind)?;
        let details = self.map.catalog().food_details(kind)?;
        let med = details.category == "MED";
        let potion = details.category == "DRINK" && def.flags.contains("NO_INGEST");
        if !med && !potion {
            return None;
        }
        let action = drug_action_of(def, &details.category)?;
        if med && matches!(action.rule, UseRule::Drug(ref d) if !self.drug_effects_known(d)) {
            return None;
        }
        if potion && matches!(action.rule, UseRule::Drug(ref d) if !self.drug_effects_known(d)) {
            return None;
        }
        let mut stats = details.serving;
        if def.flags.contains("NO_INGEST") {
            stats.kcal = 0;
            stats.quench = 0;
        }
        Some(stats)
    }

    fn drug_effects_known(&self, drug: &DrugUse) -> bool {
        let data = self.map.catalog();
        drug.effects.iter().all(|eff| {
            matches!(
                eff.id.as_str(),
                "foodpoison" | "cough_suppress" | "nausea" | "sleep" | "downed"
            ) || data
                .effect_rule(&eff.id)
                .is_some_and(|rule| self.in_wave(rule.wave))
        }) && drug.fields.keys().all(|fid| field_kind(fid).is_some())
    }

    pub(in crate::world) fn drug_submerged_refusal(&self, serving: &Serving) -> bool {
        self.oxygen().is_some()
            && !self.has_mutation("WATERSLEEP")
            && self.is_drug_comestible(serving.kind)
    }

    /// Why a comestible drug `id` would be refused for missing tools/fire or
    /// because the survivor is already smoking.
    pub fn dose_refusal(&self, id: u64) -> Option<DoseDenial> {
        if !self.in_wave(gates::SM_DRUGS) {
            return None;
        }
        let kind = self.food(id)?.kind;
        let def = self.item_definition(kind)?;
        let details = self.map.catalog().food_details(kind)?;
        let action = drug_action_of(def, &details.category)?;
        match &action.rule {
            UseRule::Drug(drug) => self.dose_denial(drug),
            _ => None,
        }
    }

    pub(in crate::world) fn dose_serving_refusal(&self, serving: &Serving) -> Option<DoseDenial> {
        let def = self.item_definition(serving.kind)?;
        let details = self.map.catalog().food_details(serving.kind)?;
        let action = drug_action_of(def, &details.category)?;
        match &action.rule {
            UseRule::Drug(drug) => self.dose_denial(drug),
            _ => None,
        }
    }

    pub(in crate::world) fn drug_moves(&self, kind: Item, base: u32) -> u32 {
        let Some(def) = self.item_definition(kind) else {
            return base;
        };
        let Some(details) = self.map.catalog().food_details(kind) else {
            return base;
        };
        let Some(action) = drug_action_of(def, &details.category) else {
            return base;
        };
        match &action.rule {
            UseRule::Drug(drug) => base.saturating_add(drug.moves.max(0) as u32),
            UseRule::Untyped => base + Remedy::of(&action.action).map_or(0, remedy_moves),
            _ => base,
        }
    }

    /// `BEFORE` row apply: run `take_drug` or `take_remedy` before slot effects.
    pub(in crate::world) fn apply_dose_action(&mut self, serving: &Serving) {
        let action = {
            let Some(def) = self.item_definition(serving.kind) else {
                return;
            };
            let Some(details) = self.map.catalog().food_details(serving.kind) else {
                return;
            };
            let Some(action) = drug_action_of(def, &details.category) else {
                return;
            };
            match &action.rule {
                UseRule::Drug(drug) => Ok(drug.clone()),
                UseRule::Untyped => match Remedy::of(&action.action) {
                    Some(remedy) => Err(remedy),
                    None => return,
                },
                _ => return,
            }
        };
        match action {
            Ok(drug) => self.take_drug(&drug),
            Err(remedy) => self.take_remedy(serving.kind, remedy),
        }
    }

    /// True if any carried item has quality `SMOKE_PIPE >= 1`.
    fn has_smoke_pipe(&self) -> bool {
        let Ok(recipes) = self.map.catalog().recipe_catalog() else {
            return false;
        };
        self.items
            .batches()
            .filter(|(_, b)| b.position.is_none())
            .any(|(_, b)| {
                recipes
                    .quality(self.item_id(b.kind), "SMOKE_PIPE")
                    .is_some_and(|q| q >= 1)
            })
    }

    fn has_carried_item(&self, id: &str) -> bool {
        self.items
            .batches()
            .filter(|(_, b)| b.position.is_none())
            .any(|(_, b)| {
                self.item_id(b.kind) == id
                    || b.contents
                        .is_some_and(|c| self.item_id(c.kind) == id && c.charges > 0)
            })
    }

    fn carried_charges(&self, id: &str) -> u32 {
        let mut total = 0u32;
        for (item_id, b) in self.items.batches().filter(|(_, b)| b.position.is_none()) {
            if let Some(c) = b.contents {
                if self.item_id(c.kind) == id {
                    total = total.saturating_add(u32::from(c.charges));
                }
            }
            if self.item_id(b.kind) == id {
                let def = self.item_definition(b.kind);
                let count = if def.is_some_and(|d| d.count_by_charges) {
                    self.items
                        .portion_of(item_id)
                        .unwrap_or_else(|| def.map_or(1, |d| d.default_charges.max(1)))
                } else {
                    b.count
                };
                total = total.saturating_add(u32::from(count));
            }
        }
        total
    }

    fn spend_carried_charges(&mut self, id: &str, mut amount: u32) {
        let mut matching: Vec<u64> = self
            .items
            .batches()
            .filter(|(_, b)| {
                b.position.is_none()
                    && (self.item_id(b.kind) == id
                        || b.contents
                            .is_some_and(|c| self.item_id(c.kind) == id && c.charges > 0))
            })
            .map(|(item_id, _)| item_id)
            .collect();
        matching.sort_unstable();
        for item_id in matching {
            if amount == 0 {
                break;
            }
            let Some((_, b)) = self.items.batch(item_id) else {
                continue;
            };
            if let Some(mut c) = b.contents {
                if self.item_id(c.kind) == id {
                    let take = amount.min(u32::from(c.charges));
                    c.charges -= take as u16;
                    amount -= take;
                    let batch = self.items.isolate(item_id);
                    if c.charges == 0 {
                        batch.clear_contents();
                    } else {
                        batch.contents = Some(c);
                    }
                    continue;
                }
            }
            if self.item_id(b.kind) == id {
                let def = self.item_definition(b.kind);
                let charged = def.is_some_and(|d| d.count_by_charges);
                if charged {
                    let have = self
                        .items
                        .portion_of(item_id)
                        .unwrap_or_else(|| def.map_or(1, |d| d.default_charges.max(1)));
                    let take = amount.min(u32::from(have));
                    amount -= take;
                    if u32::from(have) > take {
                        self.items.set_portion(item_id, Some(have - take as u16));
                    } else {
                        self.items.set_portion(item_id, None);
                        self.items.consume_one(item_id);
                    }
                } else {
                    let take = amount.min(u32::from(b.count));
                    amount -= take;
                    self.spend_carried(item_id, take as u16);
                }
            }
        }
    }

    pub(in crate::world) fn has_fire_for(&self, charges: u32) -> bool {
        let mut copy = self.clone();
        copy.take_fire(charges)
    }

    /// BN `consume_drug_iuse::use` prerequisite checks (steps 1-3). Draws no
    /// random number and changes nothing.
    pub(in crate::world) fn dose_denial(&self, drug: &DrugUse) -> Option<DoseDenial> {
        let data = self.map.catalog();
        for tool in drug.tools_needed.keys() {
            if tool == "syringe" && self.has_syringe() {
                continue;
            }
            if tool == "apparatus" {
                if !self.has_smoke_pipe() {
                    return Some(DoseDenial::Apparatus);
                }
                continue;
            }
            if !self.has_carried_item(tool) {
                return data
                    .item_kind(tool)
                    .map(DoseDenial::Tool)
                    .or(Some(DoseDenial::Apparatus));
            }
        }
        for (consumable, &needed) in &drug.charges_needed {
            let count = if needed <= 0 { 1 } else { needed as u32 };
            if consumable == "fire" {
                if !self.has_fire_for(count) {
                    return Some(DoseDenial::NoFire);
                }
            } else if self.carried_charges(consumable) < count {
                return data
                    .item_kind(consumable)
                    .map(DoseDenial::Charges)
                    .or(Some(DoseDenial::NoFire));
            }
        }
        if drug.lit_item.is_some() && self.features.smoke.is_some() {
            return Some(DoseDenial::Smoking);
        }
        None
    }

    pub(super) fn effect_remaining(&self, id: &str) -> u32 {
        self.native_modifiers()
            .filter(|m| m.id == id)
            .map(|m| (m.remaining_moves / SECOND) as u32)
            .max()
            .unwrap_or(0)
    }

    /// `consume_drug_iuse::use` steps 5-14.
    pub(in crate::world) fn take_drug(&mut self, drug: &DrugUse) {
        let now = self.elapsed_moves / SECOND;
        if drug.smoking_minutes > 0 {
            if let Some(lit) = &drug.lit_item {
                let ends = now + (drug.smoking_minutes as u64) * 60;
                let seed = self
                    .needs
                    .as_mut()
                    .map_or(self.combat.0 ^ ends, |n| n.rolls().next());
                self.features.smoke = Some(Box::new(Smoke::new(lit.clone(), ends, seed)));
            }
        }
        if let Some(fake_id) = &drug.fake_item {
            if let Some(fake_kind) = self.map.catalog().item_kind(fake_id) {
                self.swallow_values(fake_kind);
            }
        }
        for eff in &drug.effects {
            if eff.id == "cig"
                && drug
                    .too_much
                    .iter()
                    .any(|(eid, add)| eid == "cig" && add == "nicotine")
            {
                let limit_s = (drug.too_much_minutes * 60.0) as u32;
                if self.effect_remaining("cig") > limit_s {
                    self.push_dose_note(DoseNote::TooMuch);
                }
            }
            let seconds = eff.seconds.max(0) as u32;
            self.dose_effect(&eff.id, seconds, None);
        }
        for (stat, &amount) in &drug.stats {
            if let Some(n) = &mut self.needs {
                match stat.as_str() {
                    "hunger" => {
                        n.stored_kcal = n
                            .stored_kcal
                            .saturating_sub(amount.saturating_mul(10))
                            .clamp(0, n.healthy_kcal);
                        n.hunger = n.deficit();
                    }
                    "thirst" => {
                        n.thirst = n.thirst.saturating_add(amount).max(-100);
                    }
                    _ => {}
                }
            }
        }
        for (field_id, &intensity) in &drug.fields {
            if let Some(kind) = field_kind(field_id) {
                for _ in 0..3 {
                    let (dx, dy) = if let Some(n) = &mut self.needs {
                        (n.rolls().below(5) as i16 - 2, n.rolls().below(5) as i16 - 2)
                    } else {
                        (0, 0)
                    };
                    if let (Some(x), Some(y)) = (
                        self.player.x.checked_add_signed(dx),
                        self.player.y.checked_add_signed(dy),
                    ) {
                        let _ = self.add_field(Point { x, y }, kind, intensity.clamp(0, 255) as u8);
                    }
                }
            }
        }
        self.drug_vitamins(&drug.vitamins);
        for (consumable, &needed) in &drug.charges_needed {
            if needed <= 0 {
                continue;
            }
            if consumable == "fire" {
                self.take_fire(needed as u32);
            } else {
                self.spend_carried_charges(consumable, needed as u32);
            }
        }
        if let Some(used_up) = &drug.used_up_item {
            self.hand_over(used_up);
        }
    }

    /// Apply `NO_INGEST` medicine values of `kind` (`health_target`,
    /// `stimulant` with cap + STIMBOOST, `fatigue_mod`, and morale).
    pub(in crate::world) fn swallow_values(&mut self, kind: Item) {
        let Some(details) = self.map.catalog().food_details(kind) else {
            return;
        };
        let stats = details.serving;
        let addiction = details.addiction.clone();
        let addiction_potential = details.addiction_potential;
        let fun = details.fun;
        let item_id = self.item_id(kind).to_owned();
        let stim_before = self.needs().map_or(0, |n| n.stimulant);
        if let Some(needs) = &mut self.needs {
            needs.fatigue = needs.fatigue.saturating_sub(stats.fatigue_mod).max(0);
            Self::apply_med_health_target(needs, stats.healthy);
            needs.medication(0, stats.stimulant);
        }
        self.check_stimboost(stim_before, stats.stimulant, addiction.as_deref());
        if let Some(kind) = addiction.as_deref().filter(|_| addiction_potential > 0) {
            self.add_addiction(kind, addiction_potential);
        }
        self.apply_no_ingest_morale(&item_id, fun);
    }

    /// Update `health_target` (or `health` when `effect_symptoms` is absent).
    pub(in crate::world) fn apply_med_health_target(needs: &mut crate::Needs, health: i32) {
        if let Some(state) = &mut needs.effect_symptoms {
            state.health_target = i32::from(state.health_target)
                .saturating_add(health)
                .clamp(-200, 200) as i16;
        } else {
            needs.medication(health, 0);
        }
    }

    /// BN `Character::modify_stimulation` STIMBOOST hallucination check.
    pub(in crate::world) fn check_stimboost(
        &mut self,
        stim_before: i32,
        item_stim: i32,
        addiction: Option<&str>,
    ) {
        if !self.in_wave(gates::SM_DRUGS)
            || !self.has_mutation("STIMBOOST")
            || stim_before <= 30
            || !is_stimboost_addiction(addiction)
        {
            return;
        }
        let hours = if stim_before - item_stim < 30 {
            stim_before - 30
        } else {
            item_stim
        };
        if hours > 0 {
            self.dose_effect("visuals", (hours as u32) * 1800, None);
            self.push_dose_note(DoseNote::Dread);
        }
    }

    /// BN `Character::modify_morale` for a `NO_INGEST` medicine (`eaten = 0`,
    /// no allergy/junk entries, respects `GOURMAND` and `bio_taste_blocker`).
    pub(in crate::world) fn apply_no_ingest_morale(&mut self, item_id: &str, raw_fun: i32) {
        if raw_fun == 0 {
            return;
        }
        let mut fun = raw_fun as f32;
        let mut max = if fun < 0.0 { fun * 6.0 } else { fun * 3.0 };
        if self.has_mutation("GOURMAND") {
            if fun < -1.0 {
                max = fun;
                fun /= 2.0;
            } else if fun > 0.0 {
                max *= 3.0;
                fun = fun * 3.0 / 2.0;
            }
        }
        let mut fun = fun as i32;
        let max = max as i32;
        if fun < 0 {
            let cost = u64::from(fun.unsigned_abs()) * 1000;
            if self.bionic_active("bio_taste_blocker") && self.bionic_power_j() > cost {
                self.change_implant_power(-(cost as i64));
                fun = 0;
            }
        }
        if fun == 0 {
            return;
        }
        let kind = if fun < 0 {
            "morale_food_bad"
        } else {
            "morale_food_good"
        };
        if let Some(training) = &mut self.training {
            if self.map.catalog().morale_type(kind).is_some() {
                training.add_morale(&MoraleGain {
                    kind,
                    subject: MoraleSubject::Item(item_id.to_owned()),
                    bonus: fun,
                    max,
                    lasts: 12 * HOUR,
                    fades: 6 * HOUR,
                    capped: false,
                });
            }
        }
    }

    pub(in crate::world) fn take_remedy(&mut self, item: Item, remedy: Remedy) {
        match remedy {
            Remedy::Xanax => {
                self.dose_effect("took_xanax", 5400, None);
            }
            Remedy::Prozac => {
                if !self.native_modifier_active("took_prozac") {
                    self.dose_effect("took_prozac", 43200, None);
                } else if let Some(n) = &mut self.needs {
                    n.stimulant = n.stimulant.saturating_add(3);
                }
                let bad = self
                    .needs
                    .as_mut()
                    .is_some_and(|n| n.rolls().below(16) == 0);
                if bad {
                    let dur = self.effect_remaining("took_prozac");
                    if dur > 0 {
                        self.dose_effect("took_prozac_bad", dur, None);
                    }
                    self.push_dose_note(DoseNote::Hollow);
                }
            }
            Remedy::Sleep => {
                self.push_dose_note(DoseNote::Sleepy);
            }
            Remedy::Flumed => {
                self.dose_effect("took_flumed", 36000, None);
            }
            Remedy::Flusleep => {
                self.dose_effect("took_flumed", 43200, None);
                self.push_dose_note(DoseNote::Sleepy);
            }
            Remedy::Inhaler => {
                self.push_dose_note(DoseNote::Inhaler);
                let had_asthma =
                    self.ailments_enabled() && self.end_effect("asthma", None).unwrap_or(false);
                if !had_asthma {
                    let shake = if let Some(n) = &mut self.needs {
                        n.fatigue = n.fatigue.saturating_sub(3);
                        (n.rolls().below(20) == 0).then(|| 120 + n.rolls().below(181) as u32)
                    } else {
                        None
                    };
                    if let Some(secs) = shake {
                        self.dose_effect("shakes", secs, None);
                        self.push_dose_note(DoseNote::Shakes);
                    }
                }
                let dur = self
                    .needs
                    .as_mut()
                    .map_or(3600, |n| 3600 + n.rolls().below(3601) as u32);
                self.dose_effect("took_antiasthmatic", dur, None);
                if self.ailments_enabled() {
                    let _ = self.end_effect("smoke", None);
                }
            }
            Remedy::Stimpack => {
                self.dose_effect("stimpack", 1500, Some(2));
                if let Some(n) = &mut self.needs {
                    if let Some(s) = &mut n.effect_symptoms {
                        s.painkiller = s.painkiller.saturating_add(2);
                    }
                    n.stimulant = n.stimulant.saturating_add(20);
                    n.fatigue = n.fatigue.saturating_sub(100);
                }
                let max_stam = self.stamina_max();
                if let Some(s) = &mut self.survivor {
                    s.stamina = max_stam;
                }
            }
            Remedy::Alcohol(strength) => {
                let str_max = self.body_strength().unwrap_or(8) as i32;
                let tol = Tolerance::of(|id| self.has_mutation(id));
                if tol == Tolerance::Metabolism {
                    let stim = self
                        .map
                        .catalog()
                        .food_details(item)
                        .map_or(0, |d| d.serving.stimulant.abs());
                    if let Some(n) = &mut self.needs {
                        n.stored_kcal = n
                            .stored_kcal
                            .saturating_add(stim.saturating_mul(10))
                            .clamp(0, n.healthy_kcal);
                        n.hunger = n.deficit();
                        n.stimulant = n.stimulant.saturating_add(stim);
                    }
                }
                let secs = alcohol::drunk_seconds(strength, str_max, tol);
                if secs > 0 {
                    self.dose_effect("drunk", secs as u32, None);
                } else if secs < 0 && self.ailments_enabled() {
                    self.trim_whole_effect("drunk", secs.unsigned_abs());
                }
            }
            late => self.take_late_remedy(item, late),
        }
    }

    pub(in crate::world) fn dose_effect(&mut self, id: &str, seconds: u32, level: Option<u16>) {
        self.dose_effect_at(id, seconds, level, self.elapsed_moves / SECOND);
    }

    /// Route any effect id of a drug to the store that owns it.
    pub(in crate::world) fn dose_effect_at(
        &mut self,
        id: &str,
        seconds: u32,
        level: Option<u16>,
        second: u64,
    ) {
        match id {
            "foodpoison" => {
                if !self.mutations().any(|m| m.food_poison_immune)
                    && !self.installed_bionics().any(|(b, _)| b.food_poison_immune)
                {
                    if let Some(n) = &mut self.needs {
                        n.sickness_seconds = n.sickness_seconds.saturating_add(seconds).min(86400);
                    }
                }
            }
            "cough_suppress" => {
                if let Some(p) = self.needs.as_mut().and_then(|n| n.infestation.as_mut()) {
                    p.cough_suppress_seconds = p
                        .cough_suppress_seconds
                        .saturating_add(seconds)
                        .min(i32::MAX as u32);
                }
            }
            "nausea" => {
                if let Some(p) = self.needs.as_mut().and_then(|n| n.infestation.as_mut()) {
                    p.nausea_seconds = p
                        .nausea_seconds
                        .saturating_add(seconds.min(900) as u16)
                        .min(900);
                }
            }
            "sleep" => {
                if let Some(s) = self.needs.as_mut().and_then(|n| n.effect_symptoms.as_mut()) {
                    s.set_forced_sleep_max(seconds, second);
                }
            }
            "downed" => {
                self.inflict_if_active(
                    crate::CombatCondition::Downed,
                    second * SECOND,
                    seconds.min(u32::from(u16::MAX)) as u16,
                );
            }
            other => {
                if self.ailments_enabled() && self.map.catalog().effect_rule(other).is_some() {
                    let _ = self.dose_at(
                        Dose {
                            id: other,
                            seconds,
                            part: None,
                            intensity: level.unwrap_or(0),
                        },
                        second,
                    );
                    if matches!(other, "cureall" | "cureall_lesser" | "jetinjector")
                        || other.starts_with("potion_")
                    {
                        self.cure_removed_effects(other);
                    }
                }
            }
        }
    }

    /// Remove effects listed in `removes_effects` that live outside the
    /// `ailments` store.
    fn cure_removed_effects(&mut self, id: &str) {
        let Some(removes) = self
            .map
            .catalog()
            .effect_rule(id)
            .map(|r| r.dosing.removes.clone())
        else {
            return;
        };
        for target in removes {
            match target.as_str() {
                "fungus" => {
                    if self.fungal_infections_enabled() {
                        self.cure_fungus();
                    }
                }
                "bloodworms" | "brainworms" | "paincysts" | "tapeworm" => {
                    if let Some(n) = &mut self.needs {
                        if let Some(p) = &mut n.infestation {
                            match target.as_str() {
                                "bloodworms" => p.bloodworms = false,
                                "brainworms" => p.brainworms = false,
                                "paincysts" => p.paincysts = false,
                                "tapeworm" => p.tapeworm = false,
                                _ => {}
                            }
                            n.parasites = p.any();
                        }
                    }
                }
                "blind" => {
                    if let Some(p) = self.needs.as_mut().and_then(|n| n.infestation.as_mut()) {
                        p.blind_seconds = 0;
                    }
                    if let Some(e) = &mut self.imported_effects {
                        e.shared.clear_blind();
                    }
                }
                "poison" | "badpoison" | "venom_weaken" | "venom_dmg" => {
                    let prev_sick = self.needs.as_ref().map_or(0, |n| n.sickness_seconds);
                    self.clear_spell_poison();
                    if let Some(n) = &mut self.needs {
                        n.sickness_seconds = prev_sick;
                    }
                }
                "foodpoison" => {
                    if let Some(n) = &mut self.needs {
                        n.sickness_seconds = 0;
                    }
                }
                "bite" | "bleed" => {
                    if let Some(inj) = &mut self.injuries {
                        inj.close_wounds(target == "bite");
                    }
                }
                "infected" => {
                    if let Some(inj) = &mut self.injuries {
                        inj.clear_infections();
                    }
                }
                // No CRT state for these BN effects: dermatik, stung,
                // common_cold, flu.
                _ => {}
            }
        }
    }

    /// Perform a tool-side drug / remedy action (`consume_drug`, `INHALER`,
    /// `STIMPACK`, `JET_INJECTOR`) for `uses.rs::attempt`.
    pub(in crate::world) fn attempt_drug_use(
        &self,
        id: u64,
        action: &'a UseAction,
    ) -> Option<Result<(World<'a>, UseReport), UseDenial>> {
        let batch = self.instance(id)?;
        let def = self.item_definition(batch.kind)?;
        // Comestibles go through `!`, never through the use panel.
        if self
            .map
            .catalog()
            .food_details(batch.kind)
            .is_some_and(|d| matches!(d.category.as_str(), "MED" | "FOOD" | "DRINK"))
        {
            return None;
        }
        let remedy = match &action.rule {
            UseRule::Drug(_) => None,
            UseRule::Untyped => Some(Remedy::of(&action.action)?.is_tool_action())
                .filter(|&ok| ok)
                .and_then(|_| Remedy::of(&action.action)),
            _ => return None,
        };
        if let UseRule::Drug(drug) = &action.rule {
            if !self.drug_effects_known(drug) {
                return None;
            }
        }
        let mut next = self.clone();
        next.dose_notes.clear();
        if remedy == Some(Remedy::Stimpack) && !next.items.equipped(id) {
            return Some(Err(UseDenial::NotWorn));
        }
        let cost = def.charges_per_use;
        if cost > 0 {
            let Some((holder, level)) = next.power(id) else {
                return Some(Err(UseDenial::Empty));
            };
            if level < cost {
                return Some(Err(UseDenial::Empty));
            }
            if !next.drain(holder, cost) {
                return Some(Err(UseDenial::Empty));
            }
        }
        if let UseRule::Drug(drug) = &action.rule {
            if let Some(denial) = next.dose_denial(drug) {
                return Some(Err(UseDenial::Dose(denial)));
            }
        }
        let moves = match (&action.rule, remedy) {
            (UseRule::Drug(drug), _) => {
                next.take_drug(drug);
                drug.moves.max(0) as u32
            }
            (_, Some(remedy)) => {
                next.take_remedy(batch.kind, remedy);
                0
            }
            _ => unreachable!(),
        };
        Some(Ok((
            next,
            UseReport {
                before: batch.kind,
                after: batch.kind,
                moves,
                care: None,
            },
        )))
    }

    pub(in crate::world) fn record_remedy_uses(
        &self,
        kind: Item,
        hash: &mut Fingerprint,
    ) -> Result<(), anyhow::Error> {
        for (key, action) in self.uses_of(kind).into_iter().flatten() {
            if matches!(action.rule, UseRule::Untyped)
                && Remedy::of(&action.action).is_some_and(|r| !r.is_tool_action() && !r.late())
            {
                hash.record(&("BN remedy action", key, &action.action))?;
            }
        }
        Ok(())
    }

    /// Deterministic preview of a comestible drug/drink/remedy or a tool drug.
    pub fn dose_preview(&self, id: u64) -> Option<DosePreview> {
        if !self.in_wave(gates::SM_DRUGS) {
            return None;
        }
        let item = self.instance(id)?;
        let def = self.item_definition(item.kind)?;
        let food = self.food(id);
        let action = if let Some((food_def, details)) = food.and_then(|f| {
            Some((
                self.item_definition(f.kind)?,
                self.map.catalog().food_details(f.kind)?,
            ))
        }) {
            drug_action_of(food_def, &details.category)?
        } else {
            def.uses.values().find(|a| {
                matches!(a.rule, UseRule::Drug(_))
                    || matches!(a.rule, UseRule::Untyped)
                        && Remedy::of(&a.action).is_some_and(Remedy::is_tool_action)
            })?
        };
        let mut preview = DosePreview {
            needs: Vec::new(),
            needs_apparatus: false,
            fire: None,
            effects: Vec::new(),
            stimulant: [0, 0],
            drunk: None,
            drunk_seconds: 0,
            fields: Vec::new(),
            moves: 0,
            overdose_risk: false,
        };
        let cur_stim = self.needs().map_or(0, |n| n.stimulant);
        let mut after_stim = cur_stim;
        let data = self.map.catalog();
        match &action.rule {
            UseRule::Drug(drug) => {
                for tool in drug.tools_needed.keys() {
                    if tool == "syringe" && self.has_syringe() {
                        continue;
                    }
                    if tool == "apparatus" {
                        preview.needs_apparatus = true;
                        continue;
                    }
                    if let Some(k) = data.item_kind(tool) {
                        preview.needs.push((k, self.has_carried_item(tool)));
                    }
                }
                for (c, &needed) in &drug.charges_needed {
                    let count = if needed <= 0 { 1 } else { needed as u32 };
                    if c == "fire" {
                        preview.fire = Some(self.has_fire_for(count));
                    } else if let Some(k) = data.item_kind(c) {
                        preview.needs.push((k, self.carried_charges(c) >= count));
                    }
                }
                for eff in &drug.effects {
                    let mut secs = eff.seconds.max(0) as u32;
                    if let Some(cap) = data
                        .effect_rule(&eff.id)
                        .filter(|rule| rule.max_duration > 0 && self.in_wave(rule.wave))
                        .map(|rule| rule.max_duration)
                    {
                        secs = secs.min(cap);
                    }
                    preview.effects.push((eff.id.clone(), secs));
                }
                for fid in drug.fields.keys() {
                    if let Some(fk) = field_kind(fid) {
                        preview.fields.push(fk);
                    }
                }
                if let Some(fake_id) = &drug.fake_item {
                    if let Some(fk) = data.item_kind(fake_id) {
                        if let Some(d) = data.food_details(fk) {
                            let mut n = self.needs()?.clone();
                            n.stimulant = after_stim;
                            n.medication(0, d.serving.stimulant);
                            after_stim = n.stimulant;
                        }
                    }
                }
                preview.moves = drug.moves.max(0) as u32
                    + if food.is_some() {
                        self.consume_moves(item.kind) - drug.moves.max(0) as u32
                    } else {
                        0
                    };
            }
            UseRule::Untyped => {
                if let Some(remedy) = Remedy::of(&action.action) {
                    match remedy {
                        Remedy::Xanax => preview.effects.push(("took_xanax".into(), 5400)),
                        Remedy::Prozac => {
                            if !self.native_modifier_active("took_prozac") {
                                preview.effects.push(("took_prozac".into(), 43200));
                            } else {
                                after_stim = after_stim.saturating_add(3);
                            }
                        }
                        Remedy::Flumed => preview.effects.push(("took_flumed".into(), 36000)),
                        Remedy::Flusleep => preview.effects.push(("took_flumed".into(), 43200)),
                        Remedy::Inhaler => {
                            preview.effects.push(("took_antiasthmatic".into(), 3600))
                        }
                        Remedy::Stimpack => {
                            preview.effects.push(("stimpack".into(), 1500));
                            after_stim = after_stim.saturating_add(20);
                        }
                        Remedy::Alcohol(strength) => {
                            let str_max = self.body_strength().unwrap_or(8) as i32;
                            let tol = Tolerance::of(|t| self.has_mutation(t));
                            let secs = alcohol::drunk_seconds(strength, str_max, tol);
                            preview.drunk_seconds = secs;
                            let cur = self.effect_remaining("drunk");
                            let cur_level = self
                                .native_modifiers()
                                .find(|m| m.id == "drunk")
                                .map_or(0, |m| m.intensity);
                            let next_s = if secs >= 0 {
                                cur.saturating_add(secs as u32)
                            } else {
                                cur.saturating_sub(secs.unsigned_abs())
                            };
                            let next_level = if next_s == 0 {
                                0
                            } else {
                                (next_s / 6000 + 1).min(5) as u16
                            };
                            preview.drunk = Some([cur_level, next_level]);
                            if tol == Tolerance::Metabolism {
                                let stim = data
                                    .food_details(item.kind)
                                    .map_or(0, |d| d.serving.stimulant.abs());
                                after_stim = after_stim.saturating_add(stim);
                            }
                        }
                        Remedy::Anticonvulsant => preview.effects.push(("valium".into(), 0)),
                        Remedy::Thorazine => {
                            preview.effects.push(("took_thorazine".into(), 43200));
                        }
                        Remedy::Adrenaline => preview.effects.push(("adrenaline".into(), 120)),
                        Remedy::JetInjector => {
                            preview.effects.push(("jetinjector".into(), 1200));
                            after_stim = after_stim.saturating_add(10);
                        }
                        Remedy::Sleep | Remedy::Eyedrops | Remedy::Vaccine => {}
                    }
                    if !remedy.is_tool_action() {
                        preview.moves = self.consume_moves(item.kind);
                    }
                }
            }
            _ => return None,
        }
        if food.is_some() {
            if let Some(d) = data.food_details(item.kind) {
                let mut n = self.needs()?.clone();
                n.stimulant = after_stim;
                n.medication(0, d.serving.stimulant);
                after_stim = n.stimulant;
            }
        }
        preview.stimulant = [cur_stim, after_stim];
        let ghb = preview
            .effects
            .iter()
            .any(|(id, _)| id == "took_antinarcoleptic")
            || self.native_modifier_active("took_antinarcoleptic");
        preview.overdose_risk = !(-160..=210).contains(&after_stim)
            || ghb && after_stim < -80
            || preview.drunk.is_some_and(|[_, next]| next >= 5);
        Some(preview)
    }
}
