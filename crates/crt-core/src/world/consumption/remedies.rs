//! Medicine of BN's `iuse.cpp` that came after the drugs of `drugs.rs`, and
//! the use actions of food that harms: `POISON`, `BLECH`,
//! `BLECH_BECAUSE_UNCLEAN` and `SEED`.

use super::{
    drugs::{DoseNote, Remedy},
    MealWarning, Serving,
};
use crate::{
    character::{MoraleGain, MoraleSubject},
    world::{gates, UseNote, World, MOVES_PER_TURN},
    BodyPart, CombatCondition, Item, Medicine,
};

const MINUTE: u32 = 60;
const HOUR: u32 = 60 * MINUTE;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum FoodAction {
    Poison,
    Blech,
    Unclean,
    Seed,
    Antiasthmatic,
}

/// The time that BN takes for the use, on top of the time to consume.
pub(super) fn remedy_moves(remedy: Remedy) -> u32 {
    match remedy {
        Remedy::Eyedrops => 10 * MOVES_PER_TURN,
        Remedy::Adrenaline => MOVES_PER_TURN,
        _ => 0,
    }
}

impl World<'_> {
    pub(in crate::world) fn note_use(&mut self, note: UseNote) {
        self.push_dose_note(DoseNote::Use(note));
    }

    /// What BN's `iuse::antibiotic` and `iuse::antiparasitic` say about the
    /// illness that the dose is about to treat.
    pub(super) fn note_treatment(&mut self, medicine: Medicine) {
        let Some(needs) = &self.needs else {
            return;
        };
        if medicine != Medicine::Antiparasitic {
            let sick = self
                .injuries
                .as_ref()
                .is_some_and(|i| BodyPart::ALL.iter().any(|&part| i.part(part).infected));
            if sick && !needs.disease.is_some_and(|d| d.dosed(medicine)) {
                self.note_use(UseNote::Antibiotic(medicine));
            }
            return;
        }
        let Some(worms) = needs.infestation else {
            return;
        };
        let pain = !self.has_mutation("NOPAIN");
        for (found, note) in [
            (worms.tapeworm, UseNote::Tapeworm { pain }),
            (worms.bloodworms, UseNote::Bloodworms),
            (worms.brainworms, UseNote::Brainworms { pain }),
            (worms.paincysts, UseNote::Paincysts { pain }),
        ] {
            if found {
                self.note_use(note);
            }
        }
    }

    /// What BN says when a fungus dies under the skin and spores leave it.
    pub(in crate::world) fn note_fungus(&mut self, cured: bool, shed: bool) {
        if cured {
            self.note_use(UseNote::FungusDies);
        }
        if shed && self.fungal_infection().is_none() {
            self.note_use(UseNote::SporesWarm);
        }
    }

    /// BN `rng`, both ends included, from the dice of the body.
    fn body_roll(&mut self, low: u32, high: u32) -> u32 {
        let span = u64::from(high - low) + 1;
        let roll = self.needs.as_mut().map_or(0, |n| n.rolls().below(span));
        low + roll as u32
    }

    fn end_quietly(&mut self, id: &str) -> bool {
        self.ailments_enabled() && self.end_effect(id, None).unwrap_or(false)
    }

    /// An item that a use leaves in the hands, or on the ground if it does
    /// not fit.
    pub(in crate::world) fn hand_over(&mut self, id: &str) {
        let Some(kind) = self.map.catalog().item_kind(id) else {
            return;
        };
        let dangerous = self.dangerous_pickups;
        let fits = self.can_lift(kind, 1, dangerous) && self.can_store(kind, 1, dangerous);
        let ground = (!fits && self.can_drop_at(self.player)).then_some(self.player);
        if ground.is_some() || fits {
            let _ = self.insert_items(kind, 1, ground);
        }
    }

    fn add_fatigue(&mut self, amount: i32) {
        if let Some(needs) = &mut self.needs {
            needs.fatigue = needs.fatigue.saturating_add(amount);
        }
    }

    pub(super) fn take_late_remedy(&mut self, item: Item, remedy: Remedy) {
        match remedy {
            Remedy::Eyedrops => {
                self.note_use(UseNote::Eyedrops(item));
                if self.wash_off(CombatCondition::Blinded) {
                    self.note_use(UseNote::EyesWashed);
                }
            }
            Remedy::Anticonvulsant => {
                self.note_use(UseNote::Anticonvulsant);
                let strength = self.spell_survivor().map_or(8, |s| u32::from(s.strength));
                let mut less = strength * self.body_roll(0, 10 * MINUTE);
                let mut seconds = 8 * HOUR;
                if self.has_mutation("TOLERANCE") {
                    less += HOUR;
                }
                if self.has_mutation("LIGHTWEIGHT") {
                    seconds += 2 * HOUR;
                }
                let shaking = self.native_modifier_active("shakes");
                if let Some(seconds) = seconds.checked_sub(less).filter(|&n| n > 0) {
                    self.dose_effect("valium", seconds, None);
                }
                self.end_quietly("shakes");
                if shaking {
                    self.note_use(UseNote::ShakesStopped);
                }
            }
            Remedy::Thorazine => {
                if self.end_quietly("took_thorazine") {
                    self.add_fatigue(15);
                }
                self.dose_effect("took_thorazine", 12 * HOUR, None);
                self.add_fatigue(5);
                for id in ["hallu", "visuals", "formication"] {
                    self.end_quietly(id);
                }
                if self.body_roll(1, 50) == 1 {
                    self.add_fatigue(50);
                    self.note_use(UseNote::Exhausted);
                } else {
                    self.note_use(UseNote::Wobbly);
                }
            }
            Remedy::Vaccine => {
                self.note_use(UseNote::Vaccine);
                if let Some(needs) = &mut self.needs {
                    Self::apply_med_health_target(needs, 200);
                }
                if !self.has_mutation("NOPAIN") {
                    self.add_pain(3);
                }
                self.hand_over("syringe");
            }
            Remedy::Adrenaline => {
                self.note_use(UseNote::Adrenaline);
                self.hand_over("syringe");
                if self.native_modifier_active("adrenaline") {
                    self.note_use(UseNote::HeartSpasm);
                    if let Some(needs) = &mut self.needs {
                        needs.medication(-20, 0);
                    }
                }
                self.dose_effect("adrenaline", 2 * MINUTE, None);
            }
            Remedy::JetInjector => {
                self.note_use(UseNote::JetInjector);
                // Level 1 is the time after the rush.
                self.dose_effect("jetinjector", 20 * MINUTE, Some(2));
                if let Some(needs) = &mut self.needs {
                    if let Some(state) = &mut needs.effect_symptoms {
                        state.painkiller = state.painkiller.saturating_add(20);
                    }
                    needs.stimulant = needs.stimulant.saturating_add(10);
                }
                if self.injuries().is_some() {
                    self.heal_parts(20, true);
                }
                if self.effect_remaining("jetinjector") > 20 * MINUTE {
                    self.note_use(UseNote::HeartRacing);
                }
            }
            _ => {}
        }
    }

    fn food_action(&self, kind: Item) -> Option<FoodAction> {
        if !self.in_wave(gates::SM_FOOD_ACTIONS) {
            return None;
        }
        let actions = &self.item_definition(kind)?.use_actions;
        [
            ("POISON", FoodAction::Poison),
            ("BLECH", FoodAction::Blech),
            ("BLECH_BECAUSE_UNCLEAN", FoodAction::Unclean),
            ("SEED", FoodAction::Seed),
            ("ANTIASTHMATIC", FoodAction::Antiasthmatic),
        ]
        .into_iter()
        .find_map(|(id, action)| actions.contains(id).then_some(action))
    }

    /// What BN's use action asks before the first bite.
    pub(super) fn food_action_warning(&self, kind: Item) -> Option<MealWarning> {
        match self.food_action(kind)? {
            FoodAction::Poison => (!self.has_mutation("EATDEAD")
                && !self.has_item_flag(kind, "HIDDEN_POISON"))
            .then_some(MealWarning::Poisonous),
            FoodAction::Blech => Some(MealWarning::Unhealthy),
            // The implant has BN's flag CONSUME_UNCLEAN.
            FoodAction::Unclean => {
                (!self.has_bionic("bio_digestion")).then_some(MealWarning::Unclean)
            }
            FoodAction::Seed => Some(MealWarning::Plantable),
            FoodAction::Antiasthmatic => None,
        }
    }

    pub(super) fn apply_food_action(&mut self, serving: &Serving) {
        match self.food_action(serving.kind) {
            Some(FoodAction::Poison) if !self.has_mutation("EATDEAD") => {
                if !self.has_mutation("POISRESIST") {
                    self.dose_effect("poison", 15 * MINUTE, None);
                }
                self.dose_effect("foodpoison", 3 * HOUR, None);
            }
            Some(FoodAction::Blech) => self.taste_acid(serving.kind),
            Some(FoodAction::Antiasthmatic) => {
                self.note_use(UseNote::AsthmaRelief);
                self.dose_effect("took_antiasthmatic", 24 * HOUR, None);
            }
            _ => {}
        }
    }

    /// BN `iuse::blech`. A body that makes acid turns the harm around.
    fn taste_acid(&mut self, kind: Item) {
        let hardened = self.has_mutation("ACIDPROOF") || self.has_mutation("ACIDBLOOD");
        if self.has_item_flag(kind, "ACID") && hardened {
            self.note_use(UseNote::AcidGross);
            let Some((stats, fun)) = self
                .map
                .catalog()
                .food_details(kind)
                .map(|d| (d.serving, d.fun))
            else {
                return;
            };
            if let Some(needs) = &mut self.needs {
                let kcal = 10 * super::diet::nutr(stats.kcal);
                needs.stored_kcal = needs
                    .stored_kcal
                    .saturating_sub(kcal)
                    .clamp(0, needs.healthy_kcal);
                needs.hunger = needs.deficit();
                needs.thirst = needs.thirst.saturating_add(stats.quench + 20).max(-100);
                Self::apply_med_health_target(needs, stats.healthy.saturating_neg());
            }
            let item = self.item_id(kind).to_owned();
            let gain = MoraleGain {
                kind: "morale_food_bad",
                subject: MoraleSubject::Item(item),
                bonus: fun.saturating_neg(),
                max: 60,
                lasts: HOUR as i32,
                fades: 30 * MINUTE as i32,
                capped: false,
            };
            if gain.check(self.map.catalog()).is_ok() {
                if let Some(training) = &mut self.training {
                    training.add_morale(&gain);
                }
            }
            return;
        }
        self.note_use(UseNote::AcidBurns);
        let pain = self.body_roll(32, 64) as u16;
        if !self.has_mutation("NOPAIN") {
            self.add_pain(pain);
        }
        self.dose_effect("poison", 15 * MINUTE, None);
        let harm = self.body_roll(4, 12) as i32;
        if self.injuries().is_some() {
            self.effect_damage(BodyPart::Torso, harm, true);
        }
        self.marloss_vomit();
    }
}
