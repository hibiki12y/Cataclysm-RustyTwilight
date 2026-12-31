//! What faulty implants and the radiation scrubber do on their own, second by
//! second. BN: `process_bionic`, `suffer_from_bad_bionics` and the scratching
//! of `formication`.

use super::{stream, Suffering};
use crate::world::{bionics::SignKind, gates, tactics::CombatCondition, World, MOVES_PER_TURN};
use crate::{random::Random, Dose};

const SECOND: u64 = MOVES_PER_TURN as u64;
/// The scrubber and the leukocyte breeder follow the calendar.
const SCRUB: u64 = 600;
const HEALTH: u64 = 1800;

const fn rule(
    name: &'static str,
    applies: fn(&World<'_>) -> bool,
    act: fn(&mut World<'_>, u64, Random),
) -> Suffering {
    Suffering {
        name,
        wave: gates::SM_BIONIC_SURVIVAL,
        applies,
        act,
    }
}

pub(super) const SCRUBBER: Suffering = rule(
    "bio_radscrubber",
    |w| w.survival_implants() && w.bionic_active("bio_radscrubber"),
    |w, second, _| {
        if (w.effect_epoch() + second) % SCRUB == 0 && w.exposure().is_some_and(|e| e.radiation > 0)
        {
            w.reduce_radiation(10);
            w.show_sign(SignKind::Scrubbed, second);
        }
    },
);

pub(super) const DISCHARGE: Suffering = rule(
    "bio_dis_shock",
    |w| w.faulty("bio_dis_shock"),
    |w, second, mut rolls| {
        let cost = w.trigger_power("bio_dis_shock");
        if rolls.below(7200) == 0 && w.bionic_power_j() > cost && !w.narcotized() {
            w.hurt_by_implant(1);
            w.suffer_delay = w.suffer_delay.saturating_add(150);
            w.change_implant_power(-(cost as i64));
            w.show_sign(SignKind::Discharged, second);
            w.discharge_cuffs(second);
        }
    },
);

pub(super) const TRIP: Suffering = rule(
    "bio_trip",
    |w| w.faulty("bio_trip") && w.ailments_enabled(),
    |w, second, mut rolls| {
        if rolls.below(3000) == 0
            && !w.native_modifier_active_at("visuals", second)
            && !w.narcotized()
            && !w.needs().is_some_and(|n| n.sleeping)
        {
            w.implant_effect("visuals", 600, None, second);
            w.show_sign(SignKind::Pixelated, second);
        }
    },
);

pub(super) const SPASM: Suffering = rule(
    "bio_spasm",
    |w| w.faulty("bio_spasm"),
    |w, second, mut rolls| {
        let now = second * SECOND;
        let down = w.combat_effects_enabled() && w.downed_at(now);
        if rolls.below(18000) == 0 && !down && !w.narcotized() {
            w.hurt_by_implant(1);
            if w.combat_effects_enabled() {
                w.inflict(CombatCondition::Dazed, now, 1);
                w.inflict(CombatCondition::Downed, now, 10);
            }
            w.show_sign(SignKind::Spasm, second);
        }
    },
);

pub(super) const SHAKES: Suffering = rule(
    "bio_shakes",
    |w| w.faulty("bio_shakes") && w.ailments_enabled(),
    |w, second, mut rolls| {
        let cost = w.trigger_power("bio_shakes");
        if rolls.below(7200) == 0 && w.bionic_power_j() > cost {
            w.change_implant_power(-(cost as i64));
            w.implant_effect("shakes", 300, None, second);
            w.show_sign(SignKind::Shaking, second);
        }
    },
);

pub(super) const ITCHY: Suffering = rule(
    "bio_itchy",
    |w| w.faulty("bio_itchy") && w.ailments_enabled(),
    |w, second, mut rolls| {
        if rolls.below(3000) == 0
            && !w.native_modifier_active_at("formication", second)
            && !w.narcotized()
        {
            let (part, _) = World::itching_part(rolls.below(101));
            w.implant_effect("formication", 600, Some(part), second);
            w.show_sign(SignKind::Itching, second);
        }
    },
);

pub(super) const GLOWY: Suffering = rule(
    "bio_glowy",
    |w| w.faulty("bio_glowy") && w.ailments_enabled(),
    |w, second, mut rolls| {
        let glows = w.native_modifier_active_at("glowy_led", second);
        if !glows && w.native_modifier_active_at("glowy_led", second - 1) {
            w.invalidate_visibility();
        }
        let cost = w.trigger_power("bio_glowy");
        if rolls.below(3000) == 0 && !glows && w.bionic_power_j() > cost {
            w.implant_effect("glowy_led", 300, None, second);
            w.change_implant_power(-(cost as i64));
            w.invalidate_visibility();
            w.show_sign(SignKind::Glowing, second);
        }
    },
);

/// BN lets any `formication` scratch, not only the one of a faulty implant.
pub(super) const SCRATCH: Suffering = rule(
    "formication",
    |w| w.ailments_enabled() && w.injuries().is_some() && w.has_modifier_span("formication"),
    |w, second, mut rolls| {
        if !w.native_modifier_active_at("formication", second) || w.narcotized() {
            return;
        }
        let itching: Vec<_> = w
            .modifiers_at(second * SECOND)
            .filter(|e| e.id == "formication")
            .filter_map(|e| {
                crate::BodyPart::from_id(e.part).map(|part| (part.main(), u64::from(e.intensity)))
            })
            .collect();
        let base = w.training().map_or(8, |t| t.stats.intelligence);
        let limit = 600 + 300 * u64::from(w.effective_intelligence(base));
        for (part, level) in itching {
            if rolls.below(limit) < level {
                w.suffer_delay = w.suffer_delay.saturating_add(150);
                // BN `apply_damage`: past armor, and half a point of pain is none.
                w.effect_hurt(part, 1, false);
                w.show_sign(SignKind::Scratching, second);
            }
        }
    },
);

impl World<'_> {
    fn faulty(&self, id: &str) -> bool {
        self.survival_implants() && self.has_bionic(id)
    }

    fn trigger_power(&self, id: &str) -> u64 {
        self.map
            .catalog()
            .bionic(id)
            .map_or(0, |b| u64::from(b.trigger_j))
    }

    fn hurt_by_implant(&mut self, amount: i64) {
        if self.injuries().is_some() && !self.has_mutation("NOPAIN") {
            self.spell_pain(-amount);
        }
    }

    fn implant_effect(&mut self, id: &str, seconds: u32, part: Option<&str>, second: u64) {
        let dose = Dose {
            id,
            seconds,
            part,
            intensity: 0,
        };
        // Data without the effect cannot give it.
        if self.map.catalog().effect_rule(id).is_some() {
            self.dose_at(dose, second)
                .expect("a timed effect for a live survivor");
        }
    }

    /// Whether a device of these rules can act in this second. A long wait is
    /// cut there, so power and knockdown see the second itself.
    fn implant_event_at(&self, seed: u64, second: u64) -> bool {
        let calendar = self.effect_epoch() + second;
        let fires = |id: &str, chance: u64| {
            self.has_bionic(id) && stream(seed, id, second).below(chance) == 0
        };
        self.bionic_active("bio_radscrubber") && calendar % SCRUB == 0
            || self.bionic_active("bio_leukocyte") && calendar % HEALTH == 0
            || fires("bio_dis_shock", 7200)
            || fires("bio_trip", 3000)
            || fires("bio_spasm", 18000)
            || fires("bio_shakes", 7200)
            || fires("bio_itchy", 3000)
            || fires("bio_glowy", 3000)
    }

    /// The moves to the end of the first second with such an event.
    pub(in crate::world) fn until_implant_event(&self, moves: u32) -> u32 {
        // The remote can lose its vehicle before the next power bill.
        if self.bionic_active("bio_remote") {
            return moves.min((SECOND - self.elapsed_moves % SECOND) as u32);
        }
        let moves = self.until_memory_check(moves);
        // The ledger ages at the end of each minute, after the CBM refreshes
        // morale. A longer wait must finish that minute before refreshing again.
        let moves = if self.dopamine_active() {
            let minute = 60 * SECOND;
            moves.min((minute - self.elapsed_moves % minute) as u32)
        } else {
            moves
        };
        let Some(seed) = self.environment.as_ref().map(|e| e.seed) else {
            return moves;
        };
        if !self.survival_implants() || !self.parasites_enabled() {
            return moves;
        }
        let end = (self.elapsed_moves + u64::from(moves)) / SECOND;
        (self.elapsed_moves / SECOND + 1..=end)
            .find(|&second| self.implant_event_at(seed, second))
            .map_or(moves, |second| {
                (second * SECOND - self.elapsed_moves) as u32
            })
    }
}
