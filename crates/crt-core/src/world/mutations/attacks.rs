//! The extra strikes of fangs, horns, tails, vines and tentacles beside a
//! melee hit (`Character::mutation_attacks` and `perform_special_attacks`).

use super::World;
use crate::{
    random::Random,
    world::combat::{hit_roll, AttackReport, Combatant, DamageReport, HitResult, MutationStrike},
    AttackDamage, BodySite, DamageType, DamageUnit, MonsterCombat, MutationAttack,
};

/// BN draws first and accepts a tie (`x_in_y`).
fn triggers(draw: f64, ability: u32, chance: u32) -> bool {
    draw <= f64::from(ability) / f64::from(chance)
}

/// `damage_instance::add`: units of one type are one unit.
fn merge(units: &mut Vec<AttackDamage>, unit: AttackDamage) {
    match units.iter_mut().find(|u| u.kind == unit.kind) {
        Some(old) => {
            old.amount += unit.amount;
            old.penetration += unit.penetration;
            old.armor_multiplier *= unit.armor_multiplier;
            old.damage_multiplier *= unit.damage_multiplier;
        }
        None => units.push(unit),
    }
}

/// Base damage plus the amounts for each point of strength, at most 15.
fn combined(attack: &MutationAttack, strength: u8) -> Vec<AttackDamage> {
    let mut units = Vec::new();
    for &unit in &attack.base {
        merge(&mut units, unit);
    }
    for &unit in &attack.per_strength {
        let amount = unit.amount * f32::from(strength.min(15));
        merge(&mut units, AttackDamage { amount, ..unit });
    }
    units
}

/// What the damage that BN writes in code depends on.
#[derive(Clone, Copy)]
struct Limbs {
    strength: u8,
    /// Dexterity plus unarmed skill.
    ability: u32,
    clawed: bool,
    /// A two-handed weapon, one working arm or a restricting item.
    hampered: bool,
}

/// `hardcoded_mutation_attack`. Unknown ids give no damage. Strength has no
/// limit here.
fn hardcoded(id: &str, limbs: Limbs, rolls: &mut Random) -> Vec<AttackDamage> {
    let unit = |kind, amount, damage_multiplier| {
        vec![AttackDamage {
            kind,
            amount,
            penetration: 0.,
            armor_multiplier: 1.,
            damage_multiplier,
        }]
    };
    let strength = f32::from(limbs.strength);
    let tentacles = match id {
        "BEAK_PECK" => {
            let spread = 4 + rolls.below(7) as i64;
            let hits = (i64::from(limbs.ability) - spread).clamp(1, 6);
            return unit(DamageType::Stab, hits as f32 * 10., 1.);
        }
        "VINES2" => return unit(DamageType::Bash, strength / 2., 2.),
        "VINES3" => return unit(DamageType::Bash, strength / 2., 3.),
        "ARM_TENTACLES" => 1_u8,
        "ARM_TENTACLES_4" => 3,
        "ARM_TENTACLES_8" => 7,
        _ => return Vec::new(),
    };
    let count = f32::from(tentacles - u8::from(limbs.hampered));
    if count == 0. {
        Vec::new()
    } else if limbs.clawed {
        unit(DamageType::Cut, strength / 2. + 1., count)
    } else {
        unit(DamageType::Bash, strength / 3. + 1., count)
    }
}

/// `monster::absorb_hit` and `deal_damage`: armor first, then the multiplier,
/// then one truncation for each type. Without a target nothing absorbs.
fn land(
    units: &[AttackDamage],
    target: Option<&MonsterCombat>,
    plastic: bool,
    rolls: &mut Random,
) -> Vec<DamageReport> {
    units
        .iter()
        .map(|u| {
            let armor = target.map_or(0., |s| {
                (s.resistance(u.kind) as f32 - u.penetration).max(0.) * u.armor_multiplier
            });
            let raw = (u.amount.max(0.) * u.damage_multiplier) as u16;
            let mut dealt = if target.is_some_and(|s| s.immune(u.kind)) {
                0
            } else {
                ((u.amount - armor).max(0.) * u.damage_multiplier) as u16
            };
            if plastic && u.kind == DamageType::Bash && dealt > 0 {
                dealt /= 2 + rolls.below(3) as u16;
            }
            let raw = raw.max(dealt);
            DamageReport {
                kind: u.kind,
                raw,
                blocked: raw - dealt,
                dealt,
                flared: crate::world::Flared::None,
            }
        })
        .collect()
}

/// An attack that this blow takes, with the damage before armor.
pub(in crate::world) struct Selected {
    strike: MutationStrike,
    units: Vec<AttackDamage>,
}

impl Selected {
    /// People have no natural-attack defense yet: the strike always lands
    /// with its whole damage.
    pub(in crate::world) fn units(&self) -> Vec<DamageUnit> {
        let mut unused = Random(0);
        land(&self.units, None, false, &mut unused)
            .iter()
            .map(|row| DamageUnit {
                kind: row.kind,
                amount: row.dealt,
                penetration: 0,
            })
            .collect()
    }

    /// Damage units for a resident who dodges and wears armor.
    pub(in crate::world) fn swings(&self) -> Vec<crate::world::community::Swing> {
        self.units
            .iter()
            .map(|u| crate::world::community::Swing {
                kind: u.kind,
                amount: u.amount,
                multiplier: u.damage_multiplier,
                armor: u.armor_multiplier,
                penetration: u.penetration.max(0.0) as u32,
            })
            .collect()
    }

    pub(in crate::world) fn strike(&self) -> MutationStrike {
        self.strike.clone()
    }
}

/// The natural attacks of one blow on one monster.
#[derive(Default)]
pub(in crate::world) struct Combo {
    pub reports: Vec<AttackReport>,
    /// Damage of all strikes, also beyond the health of the target.
    pub damage: u32,
    pub landed: bool,
    /// Unarmed practice for the whole combo.
    pub practice: u32,
}

impl World<'_> {
    /// `item::is_two_handed` of BN for the wielded weapon, with the present
    /// strength and the size of the body.
    fn wields_two_handed(&self) -> bool {
        let Some(it) = self.weapon_instance().and_then(|id| self.instance(id)) else {
            return false;
        };
        let strength = self.spell_survivor().map_or(8, |s| u64::from(s.strength));
        let size = self
            .natural_mutations()
            .filter_map(|m| m.body_size.as_deref())
            .last();
        let always = self
            .item_definition(it.kind)
            .is_some_and(|def| def.flags.contains("ALWAYS_TWOHAND"));
        if always && !matches!(size, Some("LARGE" | "HUGE")) {
            return true;
        }
        let factor = if always && size != Some("HUGE") { 2 } else { 4 };
        self.dimensions(it).0 / 113_000 > strength * factor
    }

    fn tentacles_hampered(&self) -> bool {
        self.working_arms() < 2
            || self.wields_two_handed()
            || self.worn_armor_ids().any(|id| {
                self.instance(id)
                    .and_then(|it| self.item_definition(it.kind))
                    .is_some_and(|def| def.flags.contains("RESTRICT_HANDS"))
            })
    }

    /// `Character::mutation_attacks`, in the order of the mutation ids. A
    /// covered part costs no draw. Blockers and requirements are checked
    /// after the draw.
    pub(in crate::world) fn natural_attacks(&self, rolls: &mut Random) -> Vec<Selected> {
        let Some(survivor) = self.spell_survivor() else {
            return Vec::new();
        };
        let ability = u32::from(survivor.dexterity) + u32::from(self.skill("unarmed"));
        let has = |id: &str| self.natural_mutations().any(|m| m.id == id);
        let mut limbs = None;
        let mut selected = Vec::new();
        for m in self.natural_mutations() {
            for (number, attack) in m.traits.attacks.iter().enumerate() {
                let covered = |site: BodySite| self.flag_covers(site, "ALLOWS_NATURAL_ATTACKS");
                if attack.site.is_some_and(covered)
                    || !triggers(rolls.uniform(), ability, attack.chance)
                    || attack.blockers.iter().any(|id| has(id))
                    || !attack.required.iter().all(|id| has(id))
                {
                    continue;
                }
                let units = if attack.hardcoded {
                    let limbs = *limbs.get_or_insert_with(|| Limbs {
                        strength: survivor.strength,
                        ability,
                        clawed: has("CLAWS_TENTACLE"),
                        hampered: self.tentacles_hampered(),
                    });
                    hardcoded(&m.id, limbs, rolls)
                } else {
                    combined(attack, survivor.strength)
                };
                if units
                    .iter()
                    .map(|u| u.amount * u.damage_multiplier)
                    .sum::<f32>()
                    > 0.
                {
                    selected.push(Selected {
                        strike: MutationStrike {
                            id: m.id.clone(),
                            attack: number as u16,
                        },
                        units,
                    });
                }
            }
        }
        selected
    }

    /// The accuracy of a natural attack: the weapon that the style uses now,
    /// its first attack and the effective dexterity. The buffs of a hit
    /// already count, as BN applies them before the natural attacks.
    pub(in crate::world) fn natural_accuracy(&mut self, now: u64) -> f32 {
        self.with_hit_buffs(now, |w| w.unbuffed_natural_accuracy(now))
    }

    /// Select all attacks, then roll each one against the same target until
    /// it is dead. Nothing changes in the world: the caller commits.
    pub(in crate::world) fn natural_strikes(
        &self,
        index: usize,
        accuracy: f32,
        dodge: i32,
        rolls: &mut Random,
    ) -> Combo {
        let selected = self.natural_attacks(rolls);
        let target = &self.zombies[index];
        let kind = target.kind;
        let def = self.monster_definition(kind);
        let defenses = self.monster_defenses(target);
        let stats = defenses.as_deref();
        let penalty = stats.map_or(0, |s| i32::from(s.size_penalty));
        let stationary = def.is_some_and(|d| d.flags.contains("IMMOBILE"));
        let plastic = def.is_some_and(|d| d.flags.contains("PLASTIC"));
        let mut hp = target.hp;
        let mut combo = Combo::default();
        for attack in selected {
            if hp == 0 {
                break;
            }
            let roll = ((hit_roll(rolls, accuracy) * 0.8) as i32)
                .saturating_sub(penalty)
                .saturating_add(if stationary { 40 } else { 0 });
            let mut report = AttackReport::new(
                Combatant::Player,
                Combatant::Monster(kind.id().to_owned()),
                roll,
                dodge,
            );
            report.mutation = Some(attack.strike);
            if report.result == HitResult::Hit {
                report.damage = land(&attack.units, stats, plastic, rolls);
                combo.landed = true;
                for row in &report.damage {
                    combo.damage = combo.damage.saturating_add(u32::from(row.dealt));
                }
                hp -= report.cap_damage(hp);
            }
            combo.reports.push(report);
        }
        if combo.landed {
            combo.practice = rolls.below(11) as u32;
        }
        combo
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(kind: DamageType, amount: f32, damage_multiplier: f32) -> AttackDamage {
        AttackDamage {
            kind,
            amount,
            penetration: 0.,
            armor_multiplier: 1.,
            damage_multiplier,
        }
    }

    fn attack(base: Vec<AttackDamage>, per_strength: Vec<AttackDamage>) -> MutationAttack {
        MutationAttack {
            player_text: "a %s".into(),
            npc_text: "b %s %s".into(),
            required: Default::default(),
            blockers: Default::default(),
            site: None,
            chance: 1,
            base,
            per_strength,
            hardcoded: false,
        }
    }

    fn limbs(strength: u8, ability: u32, clawed: bool, hampered: bool) -> Limbs {
        Limbs {
            strength,
            ability,
            clawed,
            hampered,
        }
    }

    /// What: the trigger and the strength scaling. Why: BN accepts a tie and
    /// caps strength at 15 for data damage only. How: exact numbers.
    #[test]
    fn triggers_and_strength_follow_bn() {
        use DamageType::{Bash, Stab};
        assert!(triggers(0.4, 8, 20));
        assert!(!triggers(0.4001, 8, 20));
        assert!(triggers(0.999, 8, 1));
        let club = attack(vec![], vec![unit(Bash, 3., 1.)]);
        assert_eq!(combined(&club, 20)[0].amount, 45.);
        let dragon = attack(vec![], vec![unit(Stab, 2., 1.), unit(Bash, 1., 1.)]);
        let rows = combined(&dragon, 8);
        assert_eq!((rows[0].amount, rows[1].amount), (16., 8.));
        let antlers = attack(vec![unit(Bash, -10., 1.)], vec![unit(Bash, 2., 1.)]);
        assert_eq!(combined(&antlers, 5)[0].amount, 0.);
        let mut rolls = Random(1);
        let vines = hardcoded("VINES2", limbs(20, 8, false, false), &mut rolls);
        assert_eq!((vines[0].amount, vines[0].damage_multiplier), (10., 2.));
    }

    /// What: tentacle damage and its multiplier. Why: armor is taken once and
    /// the multiplier comes after it. How: strength 9 against armor 2.
    #[test]
    fn tentacles_multiply_after_armor() {
        let armored = |units: &[AttackDamage], armor: f32| {
            let mut u = units[0];
            u.amount -= armor;
            (u.amount * u.damage_multiplier) as u16
        };
        let mut rolls = Random(1);
        let slap = hardcoded("ARM_TENTACLES_4", limbs(9, 8, false, false), &mut rolls);
        assert_eq!(land(&slap, None, false, &mut rolls)[0].raw, 12);
        assert_eq!(armored(&slap, 2.), 6);
        let rake = hardcoded("ARM_TENTACLES_4", limbs(9, 8, true, false), &mut rolls);
        assert_eq!(rake[0].kind, DamageType::Cut);
        assert_eq!(land(&rake, None, false, &mut rolls)[0].raw, 16);
        assert_eq!(armored(&rake, 2.), 10);
        let many = hardcoded("ARM_TENTACLES_8", limbs(8, 8, false, false), &mut rolls);
        assert_eq!(land(&many, None, false, &mut rolls)[0].raw, 25);
        assert_eq!(armored(&many, 2.), 11);
        assert!(hardcoded("ARM_TENTACLES", limbs(9, 8, false, true), &mut rolls).is_empty());
        let four = hardcoded("ARM_TENTACLES_4", limbs(9, 8, false, true), &mut rolls);
        assert_eq!(land(&four, None, false, &mut rolls)[0].raw, 8);
        assert!(hardcoded("UNKNOWN", limbs(9, 8, false, false), &mut rolls).is_empty());
    }

    /// What: the number of pecks. Why: it depends on dexterity, unarmed skill
    /// and one draw from 4 to 10. How: many draws give exactly the seven
    /// results of BN at ability 8 and 12.
    #[test]
    fn beak_pecks_follow_the_draw() {
        for (ability, expected) in [(8, [4, 3, 2, 1, 1, 1, 1]), (12, [6, 6, 6, 5, 4, 3, 2])] {
            let mut rolls = Random(7);
            let mut seen = [0; 7];
            for _ in 0..200 {
                let mut probe = rolls;
                let draw = probe.below(7) as usize;
                let units = hardcoded("BEAK_PECK", limbs(8, ability, false, false), &mut rolls);
                seen[draw] = (units[0].amount / 10.) as u32;
            }
            assert_eq!(seen, expected);
        }
    }
}
