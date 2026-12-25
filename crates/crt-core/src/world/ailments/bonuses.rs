//! What the timed effects do to the attributes and the speed. Every reader
//! asks here, so an imported effect and one from play count alike.
use super::{Schedule, Span, World, SECOND, WAVE, WHOLE_BODY};
use crate::ModifierRule;
use serde::Serialize;

/// One active timed effect of the survivor, with its actual contribution
/// before the character's attribute and speed limits are applied.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct NativeModifier<'a> {
    pub id: &'a str,
    pub part: &'a str,
    pub remaining_moves: u64,
    pub intensity: u16,
    pub resisted: bool,
    pub strength: i32,
    pub dexterity: i32,
    pub perception: i32,
    pub intelligence: i32,
    pub speed: i32,
}

/// Points of hit and dodge that effects take away. A bonus is negative.
#[derive(Clone, Copy, Debug, Default)]
pub(in crate::world) struct Penalty {
    pub(in crate::world) hit: f32,
    pub(in crate::world) dodge: f32,
}

impl World<'_> {
    pub fn native_modifier_active(&self, id: &str) -> bool {
        self.native_modifier_active_at(id, self.elapsed_moves / SECOND)
    }

    /// Check a symptom tick within a longer action. Its time is measured in
    /// whole seconds since import, before the tick consumes the next second.
    pub(in crate::world) fn native_modifier_active_at(&self, id: &str, second: u64) -> bool {
        self.active_modifier(id, second, false)
    }

    pub(in crate::world) fn whole_body_modifier_active_at(&self, id: &str, second: u64) -> bool {
        self.active_modifier(id, second, true)
    }

    /// True when the native modifier schedule currently holds any span for `id`.
    pub(in crate::world) fn has_modifier_span(&self, id: &str) -> bool {
        self.native_modifiers
            .as_ref()
            .is_some_and(|s| s.spans.iter().any(|span| span.id == id))
    }

    fn active_modifier(&self, id: &str, second: u64, whole_body: bool) -> bool {
        self.native_modifiers.as_ref().is_some_and(|s| {
            s.spans.iter().any(|span| {
                span.id == id
                    && (!whole_body || span.part == WHOLE_BODY)
                    && self.has_span(s, span, second)
            })
        })
    }

    /// The seconds that the effect `id` still has at `second`, and its whole
    /// length, as BN reads them from `effect::get_duration`.
    pub(in crate::world) fn effect_window(&self, id: &str, second: u64) -> Option<(u64, u64)> {
        let schedule = self.native_modifiers.as_ref()?;
        let span = schedule
            .spans
            .iter()
            .find(|span| span.id == id && self.has_span(schedule, span, second))?;
        let end = span.end();
        Some((end.saturating_sub(second), end.saturating_sub(span.start)))
    }

    /// Before wave 2 only poison had a last turn, and only with fungal rules.
    fn has_span(&self, schedule: &Schedule, span: &Span, second: u64) -> bool {
        let lingers = schedule.lingers || span.poison() && self.fungal_infections_enabled();
        span.active(second, lingers) && !self.treated(span, second)
    }

    pub fn native_modifiers(&self) -> impl Iterator<Item = NativeModifier<'_>> + '_ {
        self.modifiers_at(self.elapsed_moves)
    }

    pub(in crate::world) fn modifiers_at(
        &self,
        moves: u64,
    ) -> impl Iterator<Item = NativeModifier<'_>> + '_ {
        let second = moves / SECOND;
        self.native_modifiers.iter().flat_map(move |schedule| {
            schedule
                .spans
                .iter()
                .filter(move |span| self.has_span(schedule, span, second))
                .map(move |span| {
                    let rule = self
                        .map
                        .catalog()
                        .effect_rule(&span.id)
                        .expect("known effect");
                    let resisted = self.resists_modifier(rule, second);
                    let intensity =
                        span.level(rule, schedule.turn + span.start, second - span.start);
                    let [strength, dexterity, perception, intelligence, speed] =
                        rule.values(intensity, resisted);
                    NativeModifier {
                        id: &span.id,
                        part: &span.part,
                        remaining_moves: (span.end() * SECOND).saturating_sub(moves),
                        intensity,
                        resisted,
                        strength,
                        dexterity,
                        perception,
                        intelligence,
                        speed,
                    }
                })
        })
    }

    /// Hit and dodge modifiers of an active timed effect on the survivor.
    /// Uses normal (unresisted) `Fight` values because `catalog/status.rs`
    /// only stores the normal column today.
    pub fn modifier_fight(&self, effect: NativeModifier<'_>) -> [i32; 2] {
        if !self.contacts_enabled() {
            return [0, 0];
        }
        self.map
            .catalog()
            .effect_rule(effect.id)
            .map_or([0, 0], |rule| rule.fight_values(effect.intensity))
    }

    /// What the timed effects take from the hit and the dodge of the
    /// survivor. Each effect is cut to a whole number on its own, as BN's
    /// effect::get_mod. An effect that the old conditions hold as well counts
    /// once, with the larger value.
    pub(in crate::world) fn timed_fight(&self, now: u64) -> Penalty {
        let mut penalty = Penalty::default();
        if !self.contacts_enabled() {
            return penalty;
        }
        let mut sums = std::collections::BTreeMap::<&str, [i32; 2]>::new();
        for effect in self.modifiers_at(now) {
            let Some(rule) = self.map.catalog().effect_rule(effect.id) else {
                continue;
            };
            let [hit, dodge] = rule.fight_values(effect.intensity);
            let sum = sums.entry(effect.id).or_default();
            (sum[0], sum[1]) = (sum[0] - hit, sum[1] - dodge);
        }
        for (id, [hit, dodge]) in sums {
            let held = self.old_penalty(id, now);
            let extra = |timed: i32| {
                if held > 0. {
                    (timed as f32 - held).max(0.)
                } else {
                    timed as f32
                }
            };
            penalty.hit += extra(hit);
            penalty.dodge += extra(dodge);
        }
        // BN `eff_fun_hallu`: "Dancing fractals distract you." (miss reason 2).
        if self.hallu_peak_modifier_at(now).is_some() {
            penalty.hit += 2.0;
        }
        penalty
    }

    pub(in crate::world) fn resists_modifier(&self, rule: &ModifierRule, second: u64) -> bool {
        rule.resist_traits.iter().any(|id| self.has_mutation(id))
            || rule
                .resist_effects
                .iter()
                .any(|id| self.native_modifier_active_at(id, second))
    }

    /// Painkillers slow the survivor down. This follows from the painkiller
    /// value alone, so it has no timer and is not a row of the effect list.
    fn relief_modifier(&self) -> Option<NativeModifier<'_>> {
        let state = self
            .needs()
            .filter(|_| self.in_wave(WAVE))?
            .effect_symptoms?;
        let (id, rule, intensity) = self.map.catalog().relief(state.painkiller)?;
        let [strength, dexterity, perception, intelligence, speed] = rule.values(intensity, false);
        Some(NativeModifier {
            id,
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
    }

    pub(in crate::world) fn native_bonus(
        &self,
        attribute: impl Fn(NativeModifier<'_>) -> i32,
    ) -> i32 {
        self.native_modifiers()
            .chain(
                self.inhaled_modifiers_at(self.elapsed_moves)
                    .map(|(_, e)| e),
            )
            .chain(self.relief_modifier())
            .chain(self.stimulation_modifiers())
            .chain(self.deprivation())
            .chain(self.hallu_peak_modifier_at(self.elapsed_moves))
            .map(attribute)
            .map(i64::from)
            .sum::<i64>()
            .clamp(-1_000_000, 1_000_000) as i32
    }
}
