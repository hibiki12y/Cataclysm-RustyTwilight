//! Stimulant pseudo effects, stamina modifier, turn suffering and overdose
//! checks from BN `character_turn.cpp`, `character.cpp` and `suffer.cpp`.

use super::drugs::DoseNote;
use crate::{
    random::Random,
    world::{ailments::WHOLE_BODY, gates, suffer::Suffering, NativeModifier, Needs, World},
    CombatCondition,
};

const DENOM: u64 = 1_000_000;

/// Pseudo-effect values `(id, n)` for `stim`, `depressants` and
/// `stim_overdose`. A zero `n` means the effect is absent; otherwise BN uses
/// intensity `n + 1`.
pub(super) fn levels(stimulant: i32, boost: bool) -> [(&'static str, u16); 3] {
    let clamp = |v: i32| v.clamp(0, i32::from(u16::MAX)) as u16;
    let threshold = if boost { 60 } else { 30 };
    [
        ("stim", clamp(stimulant)),
        ("depressants", clamp(stimulant.saturating_neg())),
        ("stim_overdose", clamp(stimulant.saturating_sub(threshold))),
    ]
}

/// BN `character.cpp:8801-8813`: per-turn stamina recovery adjustment.
pub(super) fn stamina_bonus(stimulant: i32, stamina: u32, maximum: u32) -> f32 {
    if stimulant > 0 {
        (stimulant as f32 / 15.0).min(5.0)
    } else if stimulant < 0 {
        stimulant as f32 / 5.0 * stamina as f32 / maximum.max(1) as f32
    } else {
        0.0
    }
}

/// Deterministic whole-point stamina recovery for turn `second` using
/// `floor(x * (t + 1)) - floor(x * t)` without drawing a random number.
pub(in crate::world) fn stamina_gain(
    base: u32,
    stimulant: i32,
    stamina: u32,
    maximum: u32,
    second: u64,
) -> u32 {
    let bonus = stamina_bonus(stimulant, stamina, maximum);
    let total = (base as f32 + bonus).max(0.0) as f64;
    let whole = total.floor() as u32;
    let frac = ((total - total.floor()) * DENOM as f64).round() as u64;
    if frac == 0 {
        return whole;
    }
    let cur = (u128::from(second) * u128::from(frac)) / u128::from(DENOM);
    let next = (u128::from(second + 1) * u128::from(frac)) / u128::from(DENOM);
    whole.saturating_add((next - cur) as u32)
}

pub(in crate::world) const SPASM: Suffering = Suffering {
    name: "stim_spasm",
    wave: gates::SM_DRUGS,
    applies: |w| w.needs().is_some_and(|n| n.stimulant > 210),
    act: |w, second, mut rolls| {
        if rolls.below(120) == 0 && !w.knocked_down() {
            let seconds = (6 + rolls.below(15)) as u16;
            w.inflict_downed_if_active(second, seconds);
            w.push_dose_note(DoseNote::Spasm);
        }
    },
};

pub(in crate::world) const SHAKES: Suffering = Suffering {
    name: "stim_shakes",
    wave: gates::SM_DRUGS,
    applies: |w| {
        w.needs().is_some_and(|n| n.stimulant > 110) && !w.native_modifier_active("shakes")
    },
    act: |w, second, _| {
        if (w.effect_epoch() + second) % 600 == 0 {
            w.push_dose_note(DoseNote::Shakes);
            w.dose_effect_at("shakes", 901, None, second);
        }
    },
};

pub(in crate::world) const NAUSEA: Suffering = Suffering {
    name: "stim_nausea",
    wave: gates::SM_DRUGS,
    applies: |w| {
        w.needs().is_some_and(|n| n.stimulant > 75)
            && !w
                .needs()
                .and_then(|n| n.infestation)
                .is_some_and(|i| i.nausea_seconds > 0)
    },
    act: |w, second, _| {
        if (w.effect_epoch() + second) % 300 == 0 {
            w.push_dose_note(DoseNote::Nausea);
            w.dose_effect_at("nausea", 300, None, second);
        }
    },
};

pub(in crate::world) const BLACKOUT: Suffering = Suffering {
    name: "depressant_blackout",
    wave: gates::SM_DRUGS,
    applies: |w| {
        let Some(n) = w.needs() else {
            return false;
        };
        let pkill = n.effect_symptoms.map_or(0, |s| s.painkiller);
        (n.stimulant < -160 || pkill > 200) && !n.sleeping && !w.passed_out()
    },
    act: |w, second, mut rolls| {
        if rolls.below(180) == 0 {
            let seconds = (1800 + rolls.below(1801)) as u32;
            w.inflict_downed_if_active(second, seconds.min(u32::from(u16::MAX)) as u16);
            w.dose_effect_at("sleep", seconds, None, second);
            w.push_dose_note(DoseNote::Blackout);
        }
    },
};

pub(in crate::world) const FATIGUE: Suffering = Suffering {
    name: "depressant_fatigue",
    wave: gates::SM_DRUGS,
    applies: |w| {
        let Some(n) = w.needs() else {
            return false;
        };
        let pkill = n.effect_symptoms.map_or(0, |s| s.painkiller);
        n.stimulant < -60 || pkill > 130
    },
    act: |w, second, mut rolls| {
        if (w.effect_epoch() + second) % 600 == 0 {
            let added = (1 + rolls.below(2)) as i32;
            if let Some(n) = &mut w.needs {
                n.fatigue = n.fatigue.saturating_add(added);
            }
            w.push_dose_note(DoseNote::Tired);
        }
    },
};

impl World<'_> {
    /// Active stimulant pseudo effects for `native_bonus`.
    pub(in crate::world) fn stimulation_modifiers(&self) -> Vec<NativeModifier<'_>> {
        if !self.in_wave(gates::SM_DRUGS) {
            return Vec::new();
        }
        let Some(n) = self.needs() else {
            return Vec::new();
        };
        if n.stimulant == 0 {
            return Vec::new();
        }
        let data = self.map.catalog();
        let boost = self.has_mutation("STIMBOOST");
        levels(n.stimulant, boost)
            .into_iter()
            .filter_map(|(id, value)| {
                let (key, rule, intensity) = data.pseudo_effect(id, value)?;
                let [strength, dexterity, perception, intelligence, speed] =
                    rule.values(intensity, false);
                Some(NativeModifier {
                    id: key,
                    part: WHOLE_BODY,
                    remaining_moves: 0,
                    intensity,
                    resisted: false,
                    strength,
                    dexterity,
                    perception,
                    intelligence,
                    speed,
                })
            })
            .collect()
    }

    /// BN `check_needs_extremes` overdose conditions beyond `stimulant > 250`
    /// and `stimulant < -200` (which `Needs::fatal` already handles).
    pub(in crate::world) fn drug_overdose(&self) -> bool {
        self.needs()
            .is_some_and(|needs| self.is_drug_overdose(needs))
    }

    pub(in crate::world) fn is_drug_overdose(&self, needs: &Needs) -> bool {
        if !self.in_wave(gates::SM_DRUGS) {
            return false;
        }
        let pkill = needs.effect_symptoms.map_or(0, |s| s.painkiller);
        if pkill > 240 {
            return true;
        }
        if needs.stimulant < -80 && self.native_modifier_active("took_antinarcoleptic") {
            return true;
        }
        if self
            .native_modifiers()
            .any(|m| m.id == "jetinjector" && m.remaining_moves > 2400 * 100)
        {
            return true;
        }
        self.native_modifiers()
            .any(|m| m.id == "drunk" && m.intensity >= 5)
    }

    /// BN `Character::vomit` drug side effects: shorten `drunk` and end
    /// `pkill1`, `pkill2` and `pkill3` (leaving `pkill_l`).
    pub(in crate::world) fn vomit_drugs(&mut self) {
        self.vomit_vitamins();
        if !self.in_wave(gates::SM_DRUGS) {
            return;
        }
        let drop_s = if let Some(n) = &mut self.needs {
            600 + n.rolls().below(2401) as u32
        } else {
            return;
        };
        if self.ailments_enabled() {
            self.trim_whole_effect("drunk", drop_s);
            for id in ["pkill1", "pkill2", "pkill3"] {
                let _ = self.end_effect(id, None);
            }
        }
    }

    fn inflict_downed_if_active(&mut self, second: u64, seconds: u16) {
        self.inflict_if_active(CombatCondition::Downed, second * 100, seconds);
    }

    /// Helper used by `suffer` tests and `drugs.rs`.
    #[allow(dead_code)]
    pub(super) fn stimulant_random_seed(rolls: &mut Random) -> u64 {
        rolls.next()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Check pseudo-effect levels and stamina recovery values from BN.
    #[test]
    fn levels_and_stamina_match_bn() {
        assert_eq!(
            levels(20, false),
            [("stim", 20), ("depressants", 0), ("stim_overdose", 0)]
        );
        assert_eq!(
            levels(40, false),
            [("stim", 40), ("depressants", 0), ("stim_overdose", 10)]
        );
        assert_eq!(
            levels(40, true),
            [("stim", 40), ("depressants", 0), ("stim_overdose", 0)]
        );
        assert_eq!(
            levels(60, false),
            [("stim", 60), ("depressants", 0), ("stim_overdose", 30)]
        );
        assert_eq!(
            levels(-12, false),
            [("stim", 0), ("depressants", 12), ("stim_overdose", 0)]
        );
        assert_eq!(
            levels(-36, false),
            [("stim", 0), ("depressants", 36), ("stim_overdose", 0)]
        );
        assert!((stamina_bonus(30, 5000, 10000) - 2.0).abs() < 1e-5);
        assert!((stamina_bonus(75, 5000, 10000) - 5.0).abs() < 1e-5);
        assert!((stamina_bonus(200, 5000, 10000) - 5.0).abs() < 1e-5);
        assert!((stamina_bonus(-100, 10000, 10000) + 20.0).abs() < 1e-5);
        assert!((stamina_bonus(-100, 5000, 10000) + 10.0).abs() < 1e-5);
        let gained: u32 = (0..60).map(|t| stamina_gain(0, 7, 0, 10000, t)).sum();
        assert_eq!(gained, 28);
    }
}
