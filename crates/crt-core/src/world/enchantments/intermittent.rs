//! Periodic fake spells (`intermittent_activation`) and field emissions
//! (`emitter`) triggered by active relics, installed bionics, and active
//! effect passives (BN `enchantment::activate_passive`,
//! `src/enchantments/enchantment.cpp:714-725`).
//! Uses pure per-second RNG streams so save/reload stays exact with zero saved state.

use std::collections::{BTreeMap, BTreeSet};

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

    fn active_emitters(&self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        if self.relics_count() {
            self.visit_carried_relics(
                |p| !p.emitters.is_empty(),
                |id| {
                    for passive in self.item_passives(id) {
                        out.extend(passive.emitters.iter().cloned());
                    }
                    false
                },
            );
        }
        self.visit_installed_bionic_passives(
            |p| !p.emitters.is_empty(),
            |_, passive| {
                out.extend(passive.emitters.iter().cloned());
                false
            },
        );
        if self.effect_enchantments_enabled() {
            self.visit_active_effect_passives(
                |p| !p.emitters.is_empty(),
                |passive| {
                    out.extend(passive.emitters.iter().cloned());
                    false
                },
            );
        }
        out
    }

    /// Run BN `emitter` field puffs and `one_in(frequency_seconds)`
    /// intermittent enchantment triggers for every whole second in
    /// `start / SECOND + 1..=now / SECOND`.
    pub(in crate::world) fn advance_intermittent_enchantments(&mut self, start: u64) {
        if self.hp == 0 {
            return;
        }
        let emitters = if self.in_wave(gates::RELIC_EMITTER)
            && self.in_wave(gates::W_EMIT)
            && self.environment.is_some()
        {
            self.active_emitters()
        } else {
            BTreeSet::new()
        };
        let entries = if self.in_wave(gates::RELIC_INTERMITTENT_ACTIVATION) && self.combat_enabled()
        {
            self.active_intermittent_effects()
        } else {
            Vec::new()
        };
        if emitters.is_empty() && entries.is_empty() {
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
            for emitter in &emitters {
                self.emit_field_at(self.player, emitter, 1.0, second);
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

    /// Regression: enchantment `emitter` (`ENCH_SHADOW_CLOUD`,
    /// `ENCH_GAS_REMOVER_CLOUD`, `AEP_SMOKE`) puffs its declared field at the
    /// survivor's tile each second, clears `"emitter"` from
    /// `unsupported_relic_values`, stops immediately when dropped, and stays
    /// inactive on pre-gate `0.262.0`.
    #[test]
    fn emitter_puffs_fields_and_respects_wave() {
        let data = Catalog::from_json(
            &json!([
                {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
                {"type":"field_type","id":"fd_shadow","intensity_levels":[{"name":"shadow","light_override":3.7}],"half_life":"10 seconds","percent_spread":50},
                {"type":"emit","id":"emit_shadow_field","field":"fd_shadow","intensity":1,"qty":10,"chance":100},
                {"type":"TOOL","id":"shadow_charm","name":"shadow charm","symbol":";","weight":"100 g","volume":"100 ml",
                 "relic_data":{"passive_effects":[
                    {"conditions":["HELD"],"emitter":"emit_shadow_field"}
                 ]}}
            ])
            .to_string(),
        )
        .unwrap();
        let make = |wave: Wave| {
            let spec: MapSpec =
                serde_json::from_value(json!({"rows":["...","...","..."],"fill_ter":"floor"}))
                    .unwrap();
            let mut w = World::new(spec.build(&data).unwrap(), Point { x: 1, y: 1 }).unwrap();
            w.enable_wave(wave).unwrap();
            w.set_survivor(Survivor::new(&data)).unwrap();
            w.enable_environment(crate::Calendar::new(0, 12, 14).unwrap(), 42)
                .unwrap();
            let id = w
                .give_starting_item(data.item_kind("shadow_charm").unwrap())
                .unwrap();
            (w, id)
        };

        let (mut old, oid) = make(Wave::of_release("0.262.0").unwrap());
        assert_eq!(old.unsupported_relic_values(oid), vec!["emitter"]);
        old.advance_time(5 * 100).unwrap();
        assert_eq!(
            old.field_at(Point { x: 1, y: 1 }, crate::FieldKind::Shadow),
            0
        );

        let (mut cur, cid) = make(Wave::CURRENT);
        assert!(cur.unsupported_relic_values(cid).is_empty());
        cur.advance_time(100).unwrap();
        assert_eq!(
            cur.field_at(Point { x: 1, y: 1 }, crate::FieldKind::Shadow),
            1
        );
        cur.drop_item(cid, 1, Point { x: 1, y: 1 });
        assert!(cur.active_emitters().is_empty());
    }

    /// What: `arcana_react_evil_mimic` applies `arcana_evil_mimic` through
    /// `cast_intermittent_effect` with its `base_mods` stat shifts (`+2 STR`,
    /// `+1 DEX`, `-1 INT`, `-1 PER`), stays unlearnable as a player spell, and
    /// stays inactive on pre-gate `0.267.0`.
    /// Why: fixes `#544` where `stormbringer_on` and `bloodscourge` silently
    /// dropped `arcana_react_evil_mimic` over 1,800 s.
    /// How: load `arcana_evil_mimic` + `arcana_react_evil_mimic` through
    /// `load_spells` and `enable_spell_effects`, then invoke
    /// `cast_intermittent_effect` on `0.267.0` vs `Wave::CURRENT`.
    #[test]
    fn arcana_react_evil_mimic_applies_in_current_wave_and_stays_unlearnable() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let mut data = Catalog::from_json(
            &json!([
                {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
                {"type":"effect_type","id":"arcana_evil_mimic","rating":"bad","max_duration":"100 h","max_intensity":25,
                 "int_dur_factor":"1 h",
                 "base_mods":{"str_mod":[2],"dex_mod":[1],"int_mod":[-1],"per_mod":[-1],"fatigue_tick":[1800],"fatigue_chance":[6,12]}},
                {"type":"effect_type","id":"arcana_evil_mimic_active","max_duration":"4 s"}
            ])
            .to_string(),
        )
        .unwrap();
        let dir = std::env::temp_dir().join(format!("crt-b36-mimic-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let spells = json!([{
            "type":"SPELL","id":"arcana_react_evil_mimic","name":{"str":"React: Addicted To The Power"},
            "description":"x","flags":["NO_EXPLOSION_VFX","SILENT","RANDOM_DURATION"],
            "valid_targets":["self"],"effect":"target_attack","effect_str":"arcana_evil_mimic",
            "min_duration":150000,"max_duration":210000
        }]);
        std::fs::write(dir.join("spells.json"), spells.to_string()).unwrap();
        data.load_spells(&dir).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        data.enable_spell_effects(&root.join("mods/MagicalNights"))
            .unwrap();
        assert!(data
            .playable_spell("arcana_react_evil_mimic", |_| true)
            .is_none());

        let make = |wave: Wave| {
            let spec: MapSpec =
                serde_json::from_value(json!({"rows":["..."],"fill_ter":"floor"})).unwrap();
            let mut w = World::new(spec.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
            w.enable_wave(wave).unwrap();
            w.set_survivor(Survivor::new(&data)).unwrap();
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w.enable_needs().unwrap();
            w.enable_magic(8, &[]).unwrap();
            w
        };

        let mut old = make(Wave::of_release("0.267.0").unwrap());
        let mut rolls = crate::random::Random(1);
        old.cast_intermittent_effect("arcana_react_evil_mimic", 0, 1, &mut rolls);
        assert!(!old.has_spell_effect("arcana_evil_mimic"));

        let mut cur = make(Wave::CURRENT);
        let base = cur.spell_survivor().unwrap();
        let base_int = cur.spell_intelligence();
        let base_per = cur.perception();
        let mut rolls = crate::random::Random(1);
        cur.cast_intermittent_effect("arcana_react_evil_mimic", 0, 1, &mut rolls);
        assert!(cur.has_spell_effect("arcana_evil_mimic"));
        let after = cur.spell_survivor().unwrap();
        assert_eq!(after.strength, base.strength + 2);
        assert_eq!(after.dexterity, base.dexterity + 1);
        assert_eq!(cur.spell_intelligence(), base_int - 1);
        assert_eq!(cur.perception(), base_per - 1);
    }

    /// What: `arcana_react_evil_mimic` applies `arcana_evil_mimic` through
    /// `ModifierRule` (`PLAYED`) even in standalone `bn,Arcana` without
    /// `MagicalNights` / `enable_spell_effects`, applying `+2 STR`, `+1 DEX`,
    /// `-1 INT`, `-1 PER` and staying inactive on `0.270.0`.
    /// Why: fixes `#547` caught live on `0.271.0` (`case113g`), where
    /// `PowerOptions::prepare_mod_magic` omits `enable_spell_effects` without
    /// `MagicalNights` so `hit_effects.rs:224` skipped `arcana_react_evil_mimic`.
    /// How: load the shipped `Arcana_BN` `arcana_evil_mimic` effect +
    /// `arcana_react_evil_mimic` spell without `enable_spell_effects`, enable
    /// ailments (`enable_parasites`), and run `cast_intermittent_effect`.
    #[test]
    fn arcana_react_evil_mimic_applies_without_magical_nights_in_current_wave() {
        let mut data = Catalog::from_json(
            &json!([
                {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
                {"type":"effect_type","id":"arcana_evil_mimic","resist_effects":["arcana_evil_mimic_active"],
                 "apply_message":"You feel an evil presence…","rating":"bad","max_duration":"100 h","max_intensity":25,
                 "int_dur_factor":"1 h",
                 "base_mods":{"str_mod":[2],"dex_mod":[1],"int_mod":[-1],"per_mod":[-1],"fatigue_tick":[1800],"fatigue_chance":[6,12]},
                 "scaling_mods":{"str_mod":[-0.24,0.12],"dex_mod":[-0.2,0.12],"int_mod":[-0.24],"per_mod":[-0.2],"stamina_min":[2.5],"fatigue_min":[0.25]}},
                {"type":"effect_type","id":"arcana_evil_mimic_active","max_duration":"4 s"}
            ])
            .to_string(),
        )
        .unwrap();
        let dir = std::env::temp_dir().join(format!("crt-b40-mimic-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let spells = json!([{
            "type":"SPELL","id":"arcana_react_evil_mimic","name":{"str":"React: Addicted To The Power"},
            "description":"x","flags":["NO_EXPLOSION_VFX","SILENT","RANDOM_DURATION"],
            "valid_targets":["self"],"effect":"target_attack","effect_str":"arcana_evil_mimic",
            "min_duration":150000,"max_duration":210000
        }]);
        std::fs::write(dir.join("spells.json"), spells.to_string()).unwrap();
        data.load_spells(&dir).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!data.spell_progression());
        assert_eq!(
            data.effect_rule("arcana_evil_mimic").map(|r| r.wave),
            Some(crate::world::gates::MAGIC_ARCANA_EVIL_MIMIC_STANDALONE)
        );

        let make = |wave: Wave| {
            let spec: MapSpec =
                serde_json::from_value(json!({"rows":["..."],"fill_ter":"floor"})).unwrap();
            let mut w = World::new(spec.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
            w.enable_wave(wave).unwrap();
            w.set_survivor(Survivor::new(&data)).unwrap();
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w.enable_needs().unwrap();
            w.enable_disease_progression().unwrap();
            w.enable_parasites().unwrap();
            assert!(w.ailments_enabled());
            assert!(!w.spell_progression());
            w
        };

        let mut old = make(Wave::of_release("0.270.0").unwrap());
        let mut rolls = crate::random::Random(1);
        old.cast_intermittent_effect("arcana_react_evil_mimic", 0, 0, &mut rolls);
        assert!(!old.native_modifiers().any(|m| m.id == "arcana_evil_mimic"));

        let mut cur = make(Wave::CURRENT);
        let base = cur.effective_attributes().unwrap();
        let mut rolls = crate::random::Random(1);
        cur.cast_intermittent_effect("arcana_react_evil_mimic", 0, 0, &mut rolls);
        assert!(cur.native_modifiers().any(|m| m.id == "arcana_evil_mimic"));
        assert!(!cur.has_spell_effect("arcana_evil_mimic"));
        let after = cur.effective_attributes().unwrap();
        assert_eq!(after.strength, base.strength + 2);
        assert_eq!(after.dexterity, base.dexterity + 1);
        assert_eq!(after.intelligence, base.intelligence - 1);
        assert_eq!(after.perception, base.perception - 1);
    }
}
