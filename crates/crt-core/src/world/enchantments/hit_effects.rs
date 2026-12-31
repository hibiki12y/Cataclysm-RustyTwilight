//! Reactive fake spells triggered by enchantment `hit_you_effect` and
//! `hit_me_effect` entries on active relics and installed bionics (`#322`).
//! Uses a dedicated deterministic RNG stream so existing combat, wear and
//! spell rolls never shift. Gated strictly on `gates::RELIC_HIT_EFFECTS`.

use super::{gates, World};
use crate::{catalog::enchantments::HitSpell, random::Random, Point};

/// Distinct tag separating reactive enchantment rolls from combat RNG streams.
const HIT_EFFECT_TAG: u64 = 0x4849_545f_4546_4631;

impl World<'_> {
    fn hit_effect_rolls(&self, hit_me: bool) -> Random {
        let mut rolls = Random(self.combat.0 ^ HIT_EFFECT_TAG ^ u64::from(hit_me));
        for part in [self.elapsed_moves, u64::from(self.kills)] {
            rolls = Random(rolls.next() ^ part);
        }
        rolls
    }

    fn active_hit_effects(&self, hit_me: bool) -> Vec<HitSpell> {
        let mut out = Vec::new();
        if self.in_wave(gates::RELIC_HIT_EFFECTS) {
            if self.relics_count() {
                self.visit_carried_relics(
                    |p| {
                        if hit_me {
                            !p.hit_me.is_empty()
                        } else {
                            !p.hit_you.is_empty()
                        }
                    },
                    |id| {
                        for passive in self.item_passives(id) {
                            let list = if hit_me {
                                &passive.hit_me
                            } else {
                                &passive.hit_you
                            };
                            out.extend(list.iter().cloned());
                        }
                        false
                    },
                );
            }
            self.visit_installed_bionic_passives(
                |p| {
                    if hit_me {
                        !p.hit_me.is_empty()
                    } else {
                        !p.hit_you.is_empty()
                    }
                },
                |_, passive| {
                    let list = if hit_me {
                        &passive.hit_me
                    } else {
                        &passive.hit_you
                    };
                    out.extend(list.iter().cloned());
                    false
                },
            );
        }
        if self.in_wave(gates::MUTATION_HIT_EFFECTS) {
            for m in self.mutations() {
                let list = if hit_me {
                    &m.traits.hit_me
                } else {
                    &m.traits.hit_you
                };
                out.extend(list.iter().cloned());
            }
        }
        if self.effect_enchantments_enabled() {
            self.visit_active_effect_passives(
                |p| {
                    if hit_me {
                        !p.hit_me.is_empty()
                    } else {
                        !p.hit_you.is_empty()
                    }
                },
                |passive| {
                    let list = if hit_me {
                        &passive.hit_me
                    } else {
                        &passive.hit_you
                    };
                    out.extend(list.iter().cloned());
                    false
                },
            );
        }
        out
    }

    fn fire_hit_effects(&mut self, hit_me: bool, target_slot: usize, fallback_pos: Option<Point>) {
        if (!self.in_wave(gates::RELIC_HIT_EFFECTS)
            && !self.in_wave(gates::MUTATION_HIT_EFFECTS)
            && !self.in_wave(gates::EFFECT_BASE_ENCHANTMENTS))
            || !self.combat_enabled()
            || self.hp == 0
        {
            return;
        }
        let entries = self.active_hit_effects(hit_me);
        if entries.is_empty() {
            return;
        }
        let mut rolls = self.hit_effect_rolls(hit_me);
        for entry in entries {
            if self.hp == 0 {
                break;
            }
            if entry.once_in > 1 && rolls.below(u64::from(entry.once_in)) != 0 {
                continue;
            }
            let span = u64::from(entry.max_level.saturating_sub(entry.min_level)) + 1;
            let level = entry.min_level.saturating_add(rolls.below(span) as u8);
            let target = if entry.hit_self {
                self.player
            } else if let Some(pos) = self
                .monster_index(target_slot)
                .map(|i| self.zombies[i].position)
                .or(fallback_pos)
            {
                pos
            } else {
                continue;
            };
            self.cast_hit_effect(&entry.id, level, target, entry.hit_self, &mut rolls);
        }
    }

    /// BN `hit_you_effect` after landing a melee hit on `target_slot`.
    pub(in crate::world) fn trigger_hit_you_effects(
        &mut self,
        target_slot: usize,
        fallback: Point,
    ) {
        self.fire_hit_effects(false, target_slot, Some(fallback));
    }

    /// BN `hit_me_effect` after taking a melee hit from `attacker_slot`.
    pub(in crate::world) fn trigger_hit_me_effects(&mut self, attacker_slot: usize) {
        self.fire_hit_effects(true, attacker_slot, None);
    }
}

#[cfg(test)]
mod tests {
    use crate::{BodyPart, Catalog, MapSpec, Point, Survivor, Wave, World};
    use serde_json::json;

    fn catalog() -> Catalog {
        Catalog::from_json(
            &json!([
                {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
                {"type":"MONSTER","id":"dummy","name":"dummy","default_faction":"zombie","aggression":100,"morale":100,"hp":100,"speed":100,"symbol":"Z","color":"green","melee_skill":10,"melee_dice":1,"melee_dice_sides":4,"flags":["SEES"]},
                {"type":"SPELL","id":"zap_hit","name":"Zap","description":"x","effect":"target_attack","energy_source":"NONE","damage_type":"electric","valid_targets":["hostile"],"max_level":5,"min_damage":12,"max_damage":12,"min_range":1,"max_range":3,"base_energy_cost":0,"final_energy_cost":0,"base_casting_time":0,"final_casting_time":0},
                {"type":"SPELL","id":"siphon_heal","name":"Heal","description":"x","effect":"target_attack","energy_source":"NONE","valid_targets":["self"],"max_level":5,"min_damage":-6,"max_damage":-6,"min_range":0,"max_range":0,"base_energy_cost":0,"final_energy_cost":0,"base_casting_time":0,"final_casting_time":0},
                {"type":"SPELL","id":"siphon_mana","name":"Mana","description":"x","effect":"recover_energy","effect_str":"MANA","energy_source":"NONE","valid_targets":["self"],"max_level":5,"min_damage":25,"max_damage":25,"min_range":0,"max_range":0,"base_energy_cost":0,"final_energy_cost":0,"base_casting_time":0,"final_casting_time":0},
                {"type":"GENERIC","id":"zap_blade","name":"zap blade","weight":"200 g","volume":"200 ml","bashing":4,
                 "relic_data":{"passive_effects":[
                    {"conditions":["WIELD"],"hit_you_effect":[
                        {"id":"zap_hit"},
                        {"id":"siphon_heal","hit_self":true},
                        {"id":"siphon_mana","hit_self":true}]}]}},
                {"type":"ARMOR","id":"react_vest","name":"react vest","weight":"200 g","volume":"200 ml","covers":["torso"],"coverage":100,"material_thickness":1,
                 "relic_data":{"passive_effects":[
                    {"conditions":["WORN"],"hit_me_effect":[
                        {"id":"zap_hit"},
                        {"id":"siphon_heal","hit_self":true}]}]}}
            ])
            .to_string(),
        )
        .unwrap()
    }

    fn setup(data: &Catalog, wave: Wave, magic: bool) -> (World<'_>, usize) {
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["...","...","..."],"fill_ter":"floor"})).unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 1, y: 1 }).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        if magic {
            w.enable_magic(8, &[]).unwrap();
        }
        w.spawn_monster(Point { x: 2, y: 1 }, "dummy").unwrap();
        let slot = w.zombies[0].spawn_index;
        (w, slot)
    }

    /// Checks: `hit_you_effect` and `hit_me_effect` fire reactive attack,
    /// negative-damage heal, and `recover_energy` mana spells without needing
    /// `self.magic`, hide unsupported notices only in-wave, and stay inert on
    /// pre-gate `0.237.0`. Why: `#322`. How: wield/wear test relics and trigger
    /// both callbacks directly across current and `0.237.0` waves.
    #[test]
    fn hit_effects_trigger_in_wave_and_work_without_magic() {
        let data = catalog();
        let blade = data.item_kind("zap_blade").unwrap();
        let vest = data.item_kind("react_vest").unwrap();

        // With magic enabled: attack + heal + mana recovery all trigger.
        let (mut w, slot) = setup(&data, Wave::CURRENT, true);
        let bid = w.give_starting_item(blade).unwrap();
        w.wield_starting_item(bid).unwrap();
        assert!(w.unsupported_relic_values(bid).is_empty());
        w.receive_damage(BodyPart::Torso, 20, crate::InjuryKind::Bash);
        let hp_before = w.injuries().unwrap().part(BodyPart::Torso).hp;
        w.set_mana_for_test(100);
        w.trigger_hit_you_effects(slot, Point { x: 2, y: 1 });
        assert!(w.zombies[0].hp < 100, "zap_hit should damage target");
        assert!(
            w.injuries().unwrap().part(BodyPart::Torso).hp > hp_before,
            "siphon_heal should heal survivor"
        );
        assert_eq!(w.mana(), 125);

        // Without magic enabled: attack + heal still work, mana spell skips safely.
        let (mut plain, pslot) = setup(&data, Wave::CURRENT, false);
        let vid = plain.give_starting_item(vest).unwrap();
        let _ = plain.apply(crate::Action::ToggleInstance(vid));
        assert!(plain.unsupported_relic_values(vid).is_empty());
        plain.receive_damage(BodyPart::Torso, 20, crate::InjuryKind::Bash);
        let php_before = plain.injuries().unwrap().part(BodyPart::Torso).hp;
        plain.trigger_hit_me_effects(pslot);
        assert!(plain.zombies[0].hp < 100, "vest zap_hit should retaliate");
        assert!(plain.injuries().unwrap().part(BodyPart::Torso).hp > php_before);

        // Pre-gate 0.237.0 leaves both effects inactive and still lists them unsupported.
        let (mut old, oslot) = setup(&data, Wave::of_release("0.237.0").unwrap(), true);
        let oid = old.give_starting_item(blade).unwrap();
        old.wield_starting_item(oid).unwrap();
        assert_eq!(old.unsupported_relic_values(oid), vec!["hit_you_effect"]);
        old.set_mana_for_test(100);
        old.trigger_hit_you_effects(oslot, Point { x: 2, y: 1 });
        assert_eq!(old.zombies[0].hp, 100);
        assert_eq!(old.mana(), 100);
    }

    /// Checks: mutation `enchantments` and `mut_enchantments` trigger
    /// `hit_you_effect` (`MANA_SIPHON`) and `hit_me_effect` (`INK_GLANDS`)
    /// spells in-wave while staying inactive on pre-gate `0.237.0`.
    /// Why: `#354`. How: load named + inline mutation enchantments and invoke
    /// both callbacks across `Wave::CURRENT` and `0.237.0`.
    #[test]
    fn mutation_hit_effects_trigger_mana_siphon_and_retaliation() {
        let data = Catalog::from_json(
            &json!([
                {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
                {"type":"MONSTER","id":"dummy","name":"dummy","default_faction":"zombie","aggression":100,"morale":100,"hp":100,"speed":100,"symbol":"Z","color":"green","melee_skill":10,"melee_dice":1,"melee_dice_sides":4,"flags":["SEES"]},
                {"type":"SPELL","id":"zap_hit","name":"Zap","description":"x","effect":"target_attack","energy_source":"NONE","damage_type":"electric","valid_targets":["hostile"],"max_level":5,"min_damage":12,"max_damage":12,"min_range":1,"max_range":3,"base_energy_cost":0,"final_energy_cost":0,"base_casting_time":0,"final_casting_time":0},
                {"type":"SPELL","id":"siphon_mana","name":"Mana","description":"x","effect":"recover_energy","effect_str":"MANA","energy_source":"NONE","valid_targets":["self"],"max_level":5,"min_damage":25,"max_damage":25,"min_range":0,"max_range":0,"base_energy_cost":0,"final_energy_cost":0,"base_casting_time":0,"final_casting_time":0},
                {"type":"enchantment","id":"ench_siphon","hit_you_effect":[{"id":"siphon_mana","hit_self":true}]},
                {"type":"mutation","id":"TEST_SIPHON","name":"Siphon","points":1,"description":"x","enchantments":["ench_siphon"]},
                {"type":"mutation","id":"TEST_INK","name":"Ink","points":1,"description":"x","mut_enchantments":[{"hit_me_effect":[{"id":"zap_hit"}]}]}
            ])
            .to_string(),
        )
        .unwrap();
        let (mut w, slot) = setup(&data, Wave::CURRENT, true);
        w.enable_mutations(&["TEST_SIPHON", "TEST_INK"]).unwrap();
        w.set_mana_for_test(100);
        w.trigger_hit_you_effects(slot, Point { x: 2, y: 1 });
        assert_eq!(w.mana(), 125);
        w.trigger_hit_me_effects(slot);
        assert!(w.zombies[0].hp < 100);

        let (mut old, oslot) = setup(&data, Wave::of_release("0.237.0").unwrap(), true);
        old.enable_mutations(&["TEST_SIPHON", "TEST_INK"]).unwrap();
        old.set_mana_for_test(100);
        old.trigger_hit_you_effects(oslot, Point { x: 2, y: 1 });
        old.trigger_hit_me_effects(oslot);
        assert_eq!(old.mana(), 100);
        assert_eq!(old.zombies[0].hp, 100);
    }
}
