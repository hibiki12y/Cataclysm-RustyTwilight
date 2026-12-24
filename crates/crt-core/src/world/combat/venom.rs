//! Effects of a contact, the venom of ordinary blows and the poison that goes
//! the other way, from a survivor or into a monster.

use super::Struck;
use crate::catalog::{ContactEffect, EffectPart};
use crate::world::death::KillCredit;
use crate::{
    catalog::MonsterDefinition, BodyPart, CombatCondition, Dose, DoseOutcome, MonsterCondition,
    World, MOVES_PER_TURN,
};
use std::collections::BTreeSet;

const SECOND: u64 = MOVES_PER_TURN as u64;

/// The poison of each venom flag with its seconds, in the order of
/// monster::melee_attack.
fn venoms(flags: &BTreeSet<String>) -> impl Iterator<Item = (MonsterCondition, u32)> + '_ {
    [
        ("VENOM", MonsterCondition::Poisoned, 180),
        ("BADVENOM", MonsterCondition::BadlyPoisoned, 240),
        ("PARALYZEVENOM", MonsterCondition::Paralyzed, 600),
    ]
    .into_iter()
    .filter(|(flag, ..)| flags.contains(*flag))
    .map(|(_, kind, seconds)| (kind, seconds))
}

/// The BN name of a part of the survivor.
fn bn_name(part: BodyPart) -> &'static str {
    match part {
        BodyPart::Torso => "torso",
        BodyPart::Head => "head",
        BodyPart::Eyes => "eyes",
        BodyPart::ArmL => "arm_l",
        BodyPart::ArmR => "arm_r",
        BodyPart::LegL => "leg_l",
        BodyPart::LegR => "leg_r",
    }
}

/// The effects that only the old store of conditions can hold without the
/// timed effects of needs.
fn old_condition(id: &str) -> Option<CombatCondition> {
    match id {
        "poison" => Some(CombatCondition::Poisoned),
        "badpoison" => Some(CombatCondition::BadlyPoisoned),
        "venom_weaken" => Some(CombatCondition::Weakened),
        _ => None,
    }
}

impl World<'_> {
    /// One roll of `x_in_y( chance, 100 )` for each effect in turn, then the
    /// effect on `hit` or on its own part. Return the ids that took hold.
    pub(in crate::world) fn afflict_contact(
        &mut self,
        effects: &[ContactEffect],
        hit: BodyPart,
        now: u64,
    ) -> Vec<String> {
        let mut taken = Vec::new();
        for effect in effects {
            if effect.chance < 100
                && self.combat_state().rolls.below(100) >= u64::from(effect.chance)
            {
                continue;
            }
            if self.hp == 0 {
                break;
            }
            let part = match &effect.part {
                EffectPart::Hit => Some(bn_name(hit)),
                EffectPart::Named(name) => Some(name.as_str()),
                EffectPart::Whole => None,
            };
            if self.contact_effect(&effect.id, part, effect.seconds, now)
                && !taken.contains(&effect.id)
            {
                taken.push(effect.id.clone());
            }
        }
        taken
    }

    /// BN's add_effect for the survivor, in the one store that holds the id.
    fn contact_effect(&mut self, id: &str, part: Option<&str>, seconds: u32, now: u64) -> bool {
        let short = u16::try_from(seconds).unwrap_or(u16::MAX);
        match id {
            "bleed" => {
                let part = part
                    .and_then(crate::catalog::body_part)
                    .unwrap_or(BodyPart::Torso);
                self.contact_bleed(part, short);
                true
            }
            "downed" => {
                self.inflict(CombatCondition::Downed, now, short);
                self.downed_at(now)
            }
            "stunned" => {
                self.inflict(CombatCondition::Dazed, now, short);
                true
            }
            "bouldering" => {
                self.inflict(CombatCondition::Unsteady, now, short);
                true
            }
            _ => {
                let cured = old_condition(id).is_some() && self.has_spell_effect("adventure_cure");
                if cured {
                    return false;
                }
                if self.ailments_enabled() {
                    let known = self
                        .map
                        .catalog()
                        .effect_rule(id)
                        .is_some_and(|rule| self.in_wave(rule.wave));
                    if !known {
                        return false;
                    }
                    let second = now.min(self.elapsed_moves) / SECOND;
                    let outcome = self.dose_at(
                        Dose {
                            id,
                            seconds,
                            part,
                            intensity: 0,
                        },
                        second,
                    );
                    matches!(outcome, Ok(DoseOutcome::Started | DoseOutcome::Extended))
                } else if let Some(condition) = old_condition(id) {
                    self.inflict(condition, now, short);
                    true
                } else {
                    false
                }
            }
        }
    }

    /// What monster::melee_attack adds after the damage: `attack_effs` for any
    /// damage, then each venom for a cut or a stab.
    pub(in crate::world) fn venomous_blow(
        &mut self,
        def: &MonsterDefinition,
        struck: Struck,
        part: BodyPart,
        now: u64,
    ) -> Vec<String> {
        if struck.total == 0 {
            return Vec::new();
        }
        let mut taken = self.afflict_contact(&def.blows.effects, part, now);
        if struck.sharp == 0 {
            return taken;
        }
        for (kind, seconds) in venoms(&def.flags) {
            let id = kind.effect();
            if self.hp > 0
                && self.contact_effect(id, None, seconds, now)
                && !taken.iter().any(|e| e == id)
            {
                taken.push(id.into());
            }
        }
        taken
    }

    /// The same for a blow of one monster against another, whose states only
    /// some of these effects have.
    pub(in crate::world) fn venomous_ally_blow(
        &mut self,
        def: &MonsterDefinition,
        struck: Struck,
        target: usize,
    ) {
        if struck.total == 0 {
            return;
        }
        for effect in &def.blows.effects {
            if effect.chance < 100
                && self.combat_state().rolls.below(100) >= u64::from(effect.chance)
            {
                continue;
            }
            let kind = MonsterCondition::ALL
                .into_iter()
                .find(|kind| kind.effect() == effect.id);
            if let Some(kind) = kind {
                self.envenom_monster(target, kind, effect.seconds);
            }
        }
        if struck.sharp > 0 {
            for (kind, seconds) in venoms(&def.flags) {
                self.envenom_monster(target, kind, seconds);
            }
        }
    }

    /// A state of the monster of spawn slot `slot`, if the rules allow it.
    fn envenom_monster(&mut self, slot: usize, kind: MonsterCondition, seconds: u32) {
        if self.contacts_enabled() {
            // An immune monster, or a dead one, is simply not affected.
            let _ = self.afflict_monster(slot, kind, seconds, 0);
        }
    }

    /// BN's TOXICFLESH: a biter gets both poisons for five minutes.
    pub(in crate::world) fn taste_toxic_flesh(&mut self, slot: usize) {
        if self.has_survivor_trait("TOXICFLESH") {
            self.envenom_monster(slot, MonsterCondition::Poisoned, 300);
            self.envenom_monster(slot, MonsterCondition::BadlyPoisoned, 300);
        }
    }

    /// POISONOUS and POISONOUS2 of a survivor whose unarmed blow or natural
    /// attack cut or stabbed the monster of spawn slot `slot`.
    pub(in crate::world) fn poisonous_hit(&mut self, slot: usize, sharp: bool) {
        if !sharp {
            return;
        }
        if self.has_survivor_trait("POISONOUS") {
            self.envenom_monster(slot, MonsterCondition::Poisoned, 6);
        } else if self.has_survivor_trait("POISONOUS2") {
            self.envenom_monster(slot, MonsterCondition::BadlyPoisoned, 6);
        }
    }

    fn has_survivor_trait(&self, id: &str) -> bool {
        match self.mutations {
            Some(_) => self.has_mutation(id),
            None => self.training().is_some_and(|t| t.has_trait(id)),
        }
    }

    /// The damage of one second of poison on every poisoned monster.
    pub(in crate::world) fn poison_monsters(&mut self, now: u64) {
        if !self.combat_enabled() || !self.contacts_enabled() {
            return;
        }
        for kind in [MonsterCondition::Poisoned, MonsterCondition::BadlyPoisoned] {
            for slot in self.poisoned_slots(kind, now) {
                let data = self.map.catalog();
                let Some(rule) = data.effect_rule(kind.effect()) else {
                    continue;
                };
                let mut amount = 0;
                for symptom in &rule.symptoms {
                    if symptom.kind == crate::Symptom::Damage {
                        let pulse = symptom.at(1, false);
                        let rolls = &mut self.combat_state().rolls;
                        amount += pulse.draw(now / SECOND, 1., rolls).unwrap_or(0);
                    }
                }
                let amount = u16::try_from(amount).unwrap_or(0);
                if let Some(index) = self.monster_index(slot).filter(|_| amount > 0) {
                    self.apply_monster_hit(index, amount.into(), KillCredit::Other);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A species can have more than one venom. Each flag gives its own effect
    /// and time, in BN's order, and other flags give nothing.
    #[test]
    fn each_venom_flag_has_its_own_time() {
        let flags = ["PARALYZEVENOM", "BADVENOM", "VENOM", "BLEED"]
            .map(String::from)
            .into();
        let got: Vec<_> = venoms(&flags).map(|(k, s)| (k.effect(), s)).collect();
        assert_eq!(
            got,
            [("poison", 180), ("badpoison", 240), ("paralyzepoison", 600)]
        );
    }

    /// When `attack_effs` and a venom flag apply the same effect id on one
    /// blow, `AttackReport::effects` lists that id only once.
    #[test]
    fn venomous_blow_deduplicates_effect_ids() {
        let data = crate::Catalog::from_json(
            &serde_json::json!([
                {"type":"terrain","id":"t_floor","name":"floor","move_cost":2,"symbol":".","flags":["TRANSPARENT","FLAT"]},
                {"type":"effect_type","id":"paralyzepoison","name":["Slowed"],
                 "base_mods":{"dex_mod":[-0.34],"speed_mod":[-5],"hit_mod":[-0.34],"dodge_mod":[-0.34]},
                 "scaling_mods":{"dex_mod":[-0.34],"speed_mod":[-5],"hit_mod":[-0.34],"dodge_mod":[-0.34]},
                 "max_duration":"30 m","max_intensity":20,"int_add_val":1},
                {"type":"MONSTER","id":"dup_venom","hp":50,"speed":100,"vision_night":5,"aggression":100,
                 "morale":100,"melee_skill":10,"melee_dice":1,"melee_dice_sides":4,"melee_cut":4,
                 "flags":["SEES","PARALYZEVENOM"],
                 "attack_effs":[{"id":"paralyzepoison","duration":33,"chance":100}]}
            ])
            .to_string(),
        )
        .unwrap();
        let spec: crate::MapSpec = serde_json::from_value(serde_json::json!({
            "rows": ["...."], "fill_ter": "t_floor"
        }))
        .unwrap();
        let mut w = World::new(spec.build(&data).unwrap(), crate::Point { x: 0, y: 0 }).unwrap();
        w.enable_wave(crate::Wave::CURRENT).unwrap();
        w.set_survivor(crate::Survivor::new(&data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_combat_effects().unwrap();
        w.enable_needs().unwrap();
        w.enable_disease_progression().unwrap();
        w.enable_parasites().unwrap();
        w.enable_environment(crate::Calendar::new(0, 12, 14).unwrap(), 42)
            .unwrap();
        let def = data.monster_definition("dup_venom").unwrap();
        let taken = w.venomous_blow(def, Struck { total: 4, sharp: 4 }, BodyPart::Torso, 0);
        assert_eq!(taken, ["paralyzepoison"]);
    }
}
