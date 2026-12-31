//! Periodic fake spells triggered by enchantment `intermittent_activation`
//! entries on active relics, installed bionics, and active effect passives
//! (BN `enchantment::activate_passive`, `src/enchantments/enchantment.cpp:714`).
//! Uses a pure per-`(second, spell_id, occurrence)` RNG stream so long waits,
//! 1-second waits, and save/reload produce identical rolls with zero saved state.

use std::collections::BTreeMap;

use super::{gates, World};
use crate::{catalog::enchantments::HitSpell, random::Random, MOVES_PER_TURN};

const SECOND: u64 = MOVES_PER_TURN as u64;
const INTERMITTENT_TAG: u64 = 0x494e_5445_524d_4954;

fn entry_seed(base: u64, second: u64, id: &str, ordinal: u64) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in id.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    base ^ INTERMITTENT_TAG ^ hash ^ second.rotate_left(17) ^ ordinal.rotate_left(41)
}

impl World<'_> {
    fn active_intermittent_effects(&self) -> Vec<(u32, HitSpell)> {
        let mut out = Vec::new();
        if self.relics_count() {
            self.visit_carried_relics(
                |p| !p.intermittent.is_empty(),
                |id| {
                    for passive in self.item_passives(id) {
                        for group in &passive.intermittent {
                            for spell in &group.spells {
                                out.push((group.frequency_seconds, spell.clone()));
                            }
                        }
                    }
                    false
                },
            );
        }
        self.visit_installed_bionic_passives(
            |p| !p.intermittent.is_empty(),
            |_, passive| {
                for group in &passive.intermittent {
                    for spell in &group.spells {
                        out.push((group.frequency_seconds, spell.clone()));
                    }
                }
                false
            },
        );
        if self.effect_enchantments_enabled() {
            self.visit_active_effect_passives(
                |p| !p.intermittent.is_empty(),
                |passive| {
                    for group in &passive.intermittent {
                        for spell in &group.spells {
                            out.push((group.frequency_seconds, spell.clone()));
                        }
                    }
                    false
                },
            );
        }
        out
    }

    /// Run BN `one_in(frequency_seconds)` intermittent enchantment triggers
    /// for every whole second in `start / SECOND + 1..=now / SECOND`.
    pub(in crate::world) fn advance_intermittent_enchantments(&mut self, start: u64) {
        if !self.in_wave(gates::RELIC_INTERMITTENT_ACTIVATION)
            || !self.combat_enabled()
            || self.hp == 0
        {
            return;
        }
        let entries = self.active_intermittent_effects();
        if entries.is_empty() {
            return;
        }
        let end = self.elapsed_moves / SECOND;
        let first = start / SECOND + 1;
        if first > end {
            return;
        }
        for second in first..=end {
            if self.hp == 0 {
                return;
            }
            let mut ordinals: BTreeMap<&str, u64> = BTreeMap::new();
            for (freq, entry) in &entries {
                if self.hp == 0 {
                    return;
                }
                let ord = ordinals.entry(entry.id.as_str()).or_default();
                let current_ord = *ord;
                *ord += 1;
                let mut rolls = Random(entry_seed(self.combat.0, second, &entry.id, current_ord));
                if *freq > 1 && rolls.below(u64::from(*freq)) != 0 {
                    continue;
                }
                let span = u64::from(entry.max_level.saturating_sub(entry.min_level)) + 1;
                let level = entry.min_level.saturating_add(rolls.below(span) as u8);
                self.cast_intermittent_effect(&entry.id, level, second, &mut rolls);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{BodyPart, Catalog, InjuryKind, MapSpec, Point, Survivor, Wave, World};
    use serde_json::json;

    fn catalog() -> Catalog {
        Catalog::from_json(
            &json!([
                {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
                {"type":"effect_type","id":"attention","name":["Being Watched"],"rating":"bad","max_intensity":8,"max_duration":"12 h"},
                {"type":"SPELL","id":"AEP_ATTENTION_SPELL","name":"Being Watched","description":"x","valid_targets":["self"],"effect":"target_attack","effect_str":"attention","min_duration":180000,"max_duration":180000},
                {"type":"SPELL","id":"AEA_HEAL","name":"Artifact Heal","description":"x","valid_targets":["self"],"effect":"target_attack","min_damage":-2,"max_damage":-2},
                {"type":"TOOL","id":"test_eye","name":"test eye","symbol":";","weight":"100 g","volume":"100 ml",
                 "relic_data":{"passive_effects":[
                    {"conditions":["HELD"],"intermittent_activation":{"effects":[
                        {"frequency":"10 seconds","spell_effects":[{"id":"AEP_ATTENTION_SPELL"}]},
                        {"frequency":"1 seconds","spell_effects":[{"id":"AEA_HEAL"}]}
                    ]}}
                 ]}}
            ])
            .to_string(),
        )
        .unwrap()
    }

    fn world(data: &Catalog, wave: Wave) -> (World<'_>, u64) {
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["..."],"fill_ter":"floor"})).unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        w.enable_disease_progression().unwrap();
        w.enable_parasites().unwrap();
        w.enable_combat().unwrap();
        let item = w
            .give_starting_item(data.item_kind("test_eye").unwrap())
            .unwrap();
        (w, item)
    }

    fn attention_moves(world: &World<'_>) -> Option<u64> {
        world
            .native_modifiers()
            .find(|m| m.id == "attention")
            .map(|m| m.remaining_moves)
    }

    /// Regression: `intermittent_activation` triggers `attention` and
    /// negative-damage `AEA_HEAL` without requiring `MagicalNights`, matches
    /// identically across 1 long wait vs 1-second waits, clears
    /// `intermittent_activation` from `unsupported_relic_values`, and stays
    /// inactive on pre-gate `0.259.0` worlds.
    #[test]
    fn intermittent_activation_fires_deterministically_and_respects_wave() {
        let data = catalog();

        // Pre-gate release 0.259.0 keeps key unsupported and silent.
        let (mut old, oid) = world(&data, Wave::of_release("0.259.0").unwrap());
        assert_eq!(
            old.unsupported_relic_values(oid),
            vec!["intermittent_activation"]
        );
        old.advance_time(120 * 100).unwrap();
        assert!(attention_moves(&old).is_none());

        // Current wave clears unsupported list, heals via AEA_HEAL, and applies
        // attention deterministically regardless of chunking.
        let (mut long_wait, lid) = world(&data, Wave::CURRENT);
        assert!(long_wait.unsupported_relic_values(lid).is_empty());
        long_wait.receive_damage(BodyPart::Torso, 10, InjuryKind::Bash);
        let hurt_hp = long_wait.injuries().unwrap().part(BodyPart::Torso).hp;

        let (mut stepped, _) = world(&data, Wave::CURRENT);
        stepped.receive_damage(BodyPart::Torso, 10, InjuryKind::Bash);

        long_wait.advance_time(120 * 100).unwrap();
        for _ in 0..120 {
            stepped.advance_time(100).unwrap();
        }
        assert!(
            long_wait.injuries().unwrap().part(BodyPart::Torso).hp > hurt_hp,
            "expected AEA_HEAL to restore HP"
        );
        assert_eq!(attention_moves(&long_wait), attention_moves(&stepped));
        assert!(
            attention_moves(&long_wait).is_some(),
            "expected AEP_ATTENTION_SPELL to apply attention within 120s"
        );
        assert_eq!(
            long_wait.injuries().unwrap().part(BodyPart::Torso).hp,
            stepped.injuries().unwrap().part(BodyPart::Torso).hp
        );
    }
}
