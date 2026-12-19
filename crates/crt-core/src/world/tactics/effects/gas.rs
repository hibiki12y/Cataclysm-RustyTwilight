//! Gas contact occurs before effect processing. Ordinary bites and water
//! keep their own five-second poison rule until inhalation adds a BN dose.
use super::{BadlyPoisoned, CombatCondition, Poisoned, World, SECOND};
use crate::{Catalog, ModifierRule, NativeModifier};

impl CombatCondition {
    fn poison_id(self) -> Option<&'static str> {
        match self {
            Poisoned => Some("poison"),
            BadlyPoisoned => Some("badpoison"),
            _ => None,
        }
    }
}

impl Catalog {
    pub(in crate::world) fn gas_rule(&self, kind: CombatCondition) -> Option<&ModifierRule> {
        self.modifier_rule(kind.poison_id()?)
    }

    pub(in crate::world) fn gas_duration(&self, kind: CombatCondition) -> u64 {
        self.gas_rule(kind)
            .map(|r| u64::from(r.max_duration))
            .filter(|&d| d > 0)
            .unwrap_or(1800)
            * SECOND
    }
}

impl World<'_> {
    /// A duration of zero in BN remains active until the following decay.
    /// Store the first inactive move, including that final active turn.
    pub(in crate::world) fn inhale_poison(&mut self, kind: CombatCondition, turn: u64, dose: u16) {
        if self.has_spell_effect("adventure_cure") {
            return;
        }
        let now = turn * SECOND;
        let limit = self.map.catalog().gas_duration(kind);
        // When a native effect is still live, extend its clock. Its imported
        // schedule supplies the rolls and attributes up to the original expiry.
        let id = kind.poison_id().expect("inhaled poison");
        let native = self
            .modifiers_at(now - SECOND)
            .filter(|e| e.id == id && e.part == "num_bp")
            .map(|e| e.remaining_moves)
            .max()
            .unwrap_or_default();
        let effects = self
            .tactics
            .as_mut()
            .and_then(|t| t.effects.as_mut())
            .expect("combat effects");
        if kind == Poisoned {
            effects.inhaled_poison = true;
        }
        let until = effects.conditions.entry(kind).or_default();
        let remaining = until.saturating_sub(now).max(native);
        let duration = (remaining + u64::from(dose) * SECOND).min(limit);
        *until = now.saturating_add(duration);
    }

    pub(in crate::world) fn inhaled_at(&self, moves: u64) -> bool {
        self.combat_effects().is_some_and(|e| {
            (e.inhaled_poison && self.afflicted(Poisoned, moves))
                || self.afflicted(BadlyPoisoned, moves)
        })
    }

    /// Attribute previews and symptom rolls read the same resistance column.
    pub(in crate::world) fn inhaled_modifiers_at(
        &self,
        moves: u64,
    ) -> impl Iterator<Item = (CombatCondition, NativeModifier<'static>)> + '_ {
        [Poisoned, BadlyPoisoned]
            .into_iter()
            .filter_map(move |kind| {
                let state = self.combat_effects()?;
                if kind == Poisoned && !state.inhaled_poison {
                    return None;
                }
                let remaining = state.conditions.get(&kind)?.checked_sub(moves)?;
                let second = moves / SECOND;
                let id = kind.poison_id()?;
                if remaining == 0 || self.whole_body_modifier_active_at(id, second) {
                    return None;
                }
                let rule = self.map.catalog().gas_rule(kind)?;
                let resisted = self.resists_modifier(rule, second);
                let [strength, dexterity, perception, intelligence, speed] =
                    rule.values(1, resisted);
                Some((
                    kind,
                    NativeModifier {
                        id,
                        part: "num_bp",
                        remaining_moves: remaining,
                        intensity: 1,
                        resisted,
                        strength,
                        dexterity,
                        perception,
                        intelligence,
                        speed,
                    },
                ))
            })
    }
}
