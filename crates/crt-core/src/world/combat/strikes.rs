//! Accuracy, avoidance, critical strikes and player damage against monster armor.

mod estimate;
pub use estimate::MeleeEstimate;

use super::{combined, AttackReport, Combatant, Contact, DamageReport, HitResult, Lesson, Target};
use crate::world::community::{bleeds, Swing};
use crate::world::enchantments::MeleeRelic;
use crate::world::mutations::attacks::Combo;
use crate::{catalog::BuffEvent, world::martial::Bonuses};
use crate::{
    random::Random, BodyPart, DamageType, Item, MonsterCombat, Outcome, Survivor, World,
    MOVES_PER_TURN,
};

pub(in crate::world) fn hit_roll(rolls: &mut Random, accuracy: f32) -> f32 {
    accuracy * 5.0 + rolls.normal_offset(25.0) as f32
}

pub(in crate::world) fn creature_damage(
    def: Option<&crate::MonsterDefinition>,
    bash: u16,
    disarmed: bool,
) -> Vec<crate::DamageUnit> {
    let mut units = combined(def.map_or(&[], |d| d.combat.melee_damage.as_slice()), bash);
    if disarmed {
        units.retain(|unit| unit.kind == DamageType::Bash);
    }
    units
}

/// Character::crit_chance with the active survivor's perception. A `clean`
/// hit beats the dodge roll by half and needs only two of the three chances.
/// The sum is a probability only while none of the three exceeds one.
pub(in crate::world) fn critical_chance(
    survivor: Survivor,
    perception: u8,
    weapon_stats: Weapon<'_>,
    clean: bool,
) -> f64 {
    let weapon = (0.5 + 0.1 * f64::from(weapon_stats.to_hit)).clamp(0.0, 1.0);
    let stat =
        (0.25 + 0.01 * f64::from(survivor.dexterity) + 0.02 * f64::from(perception)).min(1.0);
    let skill = (0.25
        + 0.025
            * ((f64::from(survivor.melee) / 2.5).floor() + f64::from(weapon_stats.attack_skill)))
    .min(1.0);
    let triple = weapon * stat * skill;
    let extra = if clean {
        0.5 * (weapon * stat + stat * skill + weapon * skill - 3.0 * triple)
    } else {
        0.0
    };
    triple + extra
}

impl Swing {
    /// The swings of a monster or mech against armor.
    pub(in crate::world) fn of_monster(
        def: Option<&crate::MonsterDefinition>,
        bash: u16,
        disarmed: bool,
    ) -> Vec<Self> {
        creature_damage(def, bash, disarmed)
            .into_iter()
            .map(|unit| {
                let percent = def
                    .and_then(|d| d.combat.melee_armor_percent.get(&unit.kind))
                    .map_or(100, |&n| n);
                Self {
                    kind: unit.kind,
                    amount: f32::from(unit.amount),
                    multiplier: 1.0,
                    armor: f32::from(percent) / 100.0,
                    penetration: u32::from(unit.penetration),
                }
            })
            .collect()
    }
}

#[derive(Clone, Copy, Default)]
struct NaturalDamage {
    bash: u16,
    cut: u16,
    stab: u16,
    spread: u16,
    hands: u8,
}

#[derive(Clone, Copy)]
pub(in crate::world) struct Weapon<'a> {
    profile: Option<&'a crate::MeleeAttack>,
    level: u8,
    pub(in crate::world) attack_skill: u8,
    bash_skill: u8,
    cut_skill: u8,
    stab_skill: u8,
    pub(in crate::world) to_hit: i32,
    bash: u16,
    edge: DamageType,
    cutting: u16,
    piercing: u16,
    unarmed: bool,
    empty: bool,
    natural: NaturalDamage,
    pub(in crate::world) condition_multiplier: f32,
    relic: MeleeRelic,
    flaming: bool,
}

fn cutting_scale(skill: u8) -> f32 {
    if skill < 5 {
        0.8 + 0.08 * f32::from(skill)
    } else {
        0.96 + 0.04 * f32::from(skill)
    }
}

impl Weapon<'_> {
    /// BN applies armor to the unscaled amount, then multiplies and truncates
    /// the remainder. A critical slash bypasses the first five armor points.
    pub(in crate::world) fn roll(
        self,
        survivor: Survivor,
        crit: bool,
        rolls: Option<&mut Random>,
        target: Option<&MonsterCombat>,
        technique: Option<&crate::Technique>,
        buffs: &Bonuses,
    ) -> Vec<DamageReport> {
        Self::resolve_swings(self.swings(survivor, crit, rolls, technique, buffs), target)
    }

    fn resolve_swings(swings: Vec<Swing>, target: Option<&MonsterCombat>) -> Vec<DamageReport> {
        swings
            .into_iter()
            .map(|swing| {
                let raw = swing.value();
                let resistance = target.map_or(0, |stats| stats.resistance(swing.kind));
                let armor = resistance.saturating_sub(swing.penetration) as f32 * swing.armor;
                let dealt = if target.is_some_and(|stats| stats.immune(swing.kind)) {
                    0
                } else {
                    ((swing.amount - armor).max(0.0) * swing.multiplier) as u16
                };
                DamageReport {
                    kind: swing.kind,
                    raw,
                    blocked: raw - dealt,
                    dealt,
                    flared: crate::world::Flared::None,
                }
            })
            .collect()
    }

    /// The kinds of damage of one swing, before any armor.
    fn swings(
        self,
        survivor: Survivor,
        crit: bool,
        mut rolls: Option<&mut Random>,
        technique: Option<&crate::Technique>,
        buffs: &Bonuses,
    ) -> Vec<Swing> {
        let mut result = Vec::with_capacity(2);
        let mut strike =
            |kind, amount: f32, multiplier: f32, armor_multiplier: f32, penetration: u32| {
                let bonus = buffs.damage(kind);
                let attack = self
                    .profile
                    .and_then(|p| p.unit(kind))
                    .map_or(0, |u| u32::from(u.penetration));
                // `penetration` is what a critical cut adds after the relic.
                let strength = if technique
                    .is_some_and(|t| t.requirements.strength_penetration.contains(&kind))
                {
                    u32::from(survivor.strength)
                } else {
                    0
                };
                let extra = penetration.saturating_add(strength);
                let penetration = self
                    .relic
                    .penetration(kind, attack, bonus.penetration)
                    .map_or_else(
                        || {
                            extra
                                .saturating_add_signed(bonus.penetration)
                                .saturating_add(attack)
                        },
                        |changed| changed.saturating_add(extra),
                    );
                let armor_multiplier = armor_multiplier
                    * self
                        .profile
                        .and_then(|p| p.armor_percent.get(&kind))
                        .map_or(1., |&n| f32::from(n) / 100.);
                let multiplier = multiplier
                    * self.condition_multiplier
                    * bonus.multiplier
                    * technique.map_or(1., |t| f32::from(t.damage_percent(kind)) / 100.);
                result.push(Swing {
                    kind,
                    amount,
                    multiplier,
                    armor: armor_multiplier,
                    penetration,
                });
            };
        let strength = f32::from(survivor.strength);
        let mut fraction = || rolls.as_deref_mut().map_or(0.5, |rng| rng.uniform() as f32);
        let skill = f32::from(self.bash_skill);
        let weapon = (f32::from(self.bash)
            + (strength / 2.0) * (1.0 + fraction())
            + buffs.damage(DamageType::Bash).flat as f32
            + if self.unarmed { skill } else { 0. })
        .max(0.);
        let mut scale = if self.unarmed {
            cutting_scale(self.bash_skill)
        } else {
            0.7 + 0.04 * skill
        };
        let cap = 2.0 * (strength + skill);
        if !self.empty && weapon > cap {
            scale *= (1.0 + cap / weapon) / 2.0;
        }
        let floor = (strength / 20.0).min(1.0) * weapon;
        let amount = floor + (weapon - floor) * fraction() + f32::from(self.natural.bash);
        let amount = self.relic.damage(DamageType::Bash, amount);
        if crit {
            scale *= 1.5;
        }
        strike(
            DamageType::Bash,
            amount,
            scale,
            if crit { 0.5 } else { 1.0 },
            0,
        );
        for edge in [DamageType::Cut, DamageType::Stab] {
            let base = if let Some(profile) = self.profile {
                profile.amount(edge, self.level)
            } else if edge == self.edge {
                self.cutting
            } else if edge == DamageType::Stab {
                self.piercing
            } else {
                0
            };
            let extra = if edge == DamageType::Cut {
                let spread = self.natural.spread;
                let roll = if spread == 0 {
                    0
                } else {
                    rolls
                        .as_deref_mut()
                        .map_or(spread / 2, |rng| rng.below(u64::from(spread) + 1) as u16)
                };
                self.natural
                    .cut
                    .saturating_add(roll.saturating_mul(u16::from(self.natural.hands)))
            } else {
                self.natural.stab
            };
            let amount = i32::from(base) + i32::from(extra) + buffs.damage(edge).flat;
            let amount = self.relic.damage(edge, amount as f32) as i32;
            if amount <= 0 {
                continue;
            }
            let skill = f32::from(self.stab_skill);
            let stab = if skill <= 5. {
                0.66 + 0.1 * skill
            } else {
                0.86 + 0.06 * skill
            };
            let cut = cutting_scale(self.cut_skill);
            let (mult, resistance, penetration) = match (edge, crit) {
                (DamageType::Stab, true) => (stab * (1. + skill / 10.), 0.66, 0),
                (DamageType::Stab, false) => (stab, 1.0, 0),
                (_, true) => (cut * 1.25, 0.75, 5),
                (_, false) => (cut, 1.0, 0),
            };
            strike(edge, amount as f32, mult, resistance, penetration);
        }
        for kind in DamageType::ALL {
            if matches!(kind, DamageType::Bash | DamageType::Cut | DamageType::Stab) {
                continue;
            }
            if self.profile.is_none()
                && !matches!(kind, DamageType::Heat | DamageType::Electric)
                && !self.relic.adds(kind)
                && !(kind == DamageType::Heat && self.flaming)
            {
                continue;
            }
            let base = self.profile.map_or(0, |p| p.amount(kind, self.level));
            let extra_heat = if kind == DamageType::Heat && self.flaming {
                rolls
                    .as_deref_mut()
                    .map_or(4, |rng| 1 + rng.below(8) as u16)
            } else {
                0
            };
            let amount = i32::from(base) + i32::from(extra_heat) + buffs.damage(kind).flat;
            let amount = self.relic.damage(kind, amount as f32) as i32;
            if amount > 0 {
                let mult = if crit && self.profile.is_some() {
                    1.5
                } else {
                    1.
                };
                strike(kind, amount as f32, mult, 1., 0);
            }
        }
        result
    }
}

impl<'a> Weapon<'a> {
    /// The swing of a resident: the default attack of the held item, or bare
    /// hands. `skills` are unarmed, bashing, cutting and stabbing.
    pub(in crate::world) fn of_resident(
        def: Option<&'a crate::ItemDefinition>,
        level: u8,
        [unarmed_skill, bashing, cutting, stabbing]: [u8; 4],
    ) -> Self {
        let profile = def.and_then(crate::ItemDefinition::default_melee_attack);
        let unarmed = def.map_or(true, |d| d.flags.contains("UNARMED_WEAPON"));
        let edge = def.map_or(DamageType::Cut, crate::ItemDefinition::edge_type);
        let cut = def.map_or(0, |d| d.cutting_at_level(level));
        let bash = def.map_or(0, |d| {
            profile.map_or_else(|| d.bashing_at_level(level), |a| a.bash(d, level))
        });
        let skill = |kind| match kind {
            DamageType::Bash => Some(bashing),
            DamageType::Cut => Some(cutting),
            DamageType::Stab => Some(stabbing),
            _ => None,
        };
        // BN takes the skill of the last damage with one. Bare hands have no
        // damage of their own, so their criticals count no skill.
        let attack_skill = match profile {
            Some(p) => p.damage.iter().rev().find_map(|u| skill(u.kind)),
            None if cut > 0 => skill(edge),
            None => (bash > 0).then_some(bashing),
        };
        Weapon {
            profile,
            level,
            attack_skill: attack_skill.unwrap_or(0),
            bash_skill: if unarmed { unarmed_skill } else { bashing },
            cut_skill: cutting,
            stab_skill: stabbing,
            to_hit: def.map_or(0, |d| profile.map_or(d.to_hit, |a| a.to_hit)),
            bash,
            edge,
            cutting: cut,
            piercing: 0,
            unarmed,
            empty: def.is_none(),
            natural: NaturalDamage::default(),
            condition_multiplier: 1.,
            relic: MeleeRelic::default(),
            flaming: false,
        }
    }
}

impl<'a> World<'a> {
    /// Fixed damage per free hand. The unarmed bonus applies separately to
    /// each positive damage type and never to the random part.
    fn natural_bonuses(&self, skill: u8) -> impl Iterator<Item = (&crate::Mutation, [u16; 3])> {
        self.natural_mutations().filter_map(move |m| {
            let bonus = m.natural;
            if bonus.needs_activation && !self.mutation_powered(&m.id) {
                return None;
            }
            let fixed = [
                bonus.bash_dmg_bonus,
                bonus.cut_dmg_bonus,
                bonus.pierce_dmg_bonus,
            ];
            let extra = u16::from((skill / 2).min(4));
            Some((
                m,
                fixed.map(|base| {
                    if bonus.unarmed_bonus && base > 0 {
                        base.saturating_add(extra)
                    } else {
                        base
                    }
                }),
            ))
        })
    }

    /// BN `display_empty_handed_base_damage` uses both unrestricted hands,
    /// the minimum rolls and nine points per razor hand, even while armed.
    pub fn empty_hand_base_damage(&self) -> i64 {
        let skill = self.skill("unarmed");
        let base = i64::from(self.bio_cqb_skill("unarmed", skill));
        let hands = self.natural_attack_hands(false);
        if hands == 0 {
            return base;
        }
        let mut per_hand = if self.has_bionic("bio_razors") { 9 } else { 0 };
        for (m, fixed) in self.natural_bonuses(skill) {
            per_hand += fixed.into_iter().map(i64::from).sum::<i64>()
                + i64::from(m.rand_bash_min)
                + m.natural.rand_cut_bonus.map_or(0, |r| i64::from(r.min));
        }
        base + i64::from(hands) * per_hand
    }

    fn natural_damage(&self, fist: bool) -> NaturalDamage {
        let hands = self.natural_attack_hands(fist);
        let mut damage = NaturalDamage {
            hands,
            ..Default::default()
        };
        if hands == 0 {
            return damage;
        }
        let count = u16::from(hands);
        if self.has_bionic("bio_razors") {
            damage.cut = 2 * count;
        }
        for (m, [bash, cut, stab]) in self.natural_bonuses(self.unarmed_level()) {
            damage.bash = damage.bash.saturating_add(bash.saturating_mul(count));
            damage.cut = damage.cut.saturating_add(cut.saturating_mul(count));
            damage.stab = damage.stab.saturating_add(stab.saturating_mul(count));
            if let Some(range) = m.natural.rand_cut_bonus {
                damage.cut = damage.cut.saturating_add(range.min.saturating_mul(count));
                damage.spread = damage.spread.saturating_add(range.max - range.min);
            }
        }
        damage
    }

    fn unarmed_damage(&self) -> [u16; 3] {
        #[cfg(feature = "lua")]
        if self
            .selected_rpg_mutations()
            .any(|m| m.selection.bash_dmg_bonus > 0)
        {
            let hands = if self.gloves_instance().is_some() {
                0
            } else if self.shield_instance().is_some() {
                1
            } else {
                2
            };
            let cut = self
                .mutations()
                .map(|m| m.modifiers.cut_dmg_bonus)
                .max()
                .unwrap_or(0);
            return self
                .selected_rpg_mutations()
                .fold([0, cut, 0], |[bash, cut, stab], m| {
                    [
                        bash.saturating_add(m.selection.bash_dmg_bonus.saturating_mul(hands)),
                        cut.saturating_add(m.modifiers.cut_dmg_bonus.saturating_mul(hands)),
                        stab.saturating_add(m.selection.pierce_dmg_bonus.saturating_mul(hands)),
                    ]
                });
        }
        [0, self.mutation_modifiers().cut_dmg_bonus, 0]
    }
    #[cfg(test)]
    pub(in crate::world) fn melee_cut_and_ap(
        &self,
        weapon: Item,
    ) -> (i32, Option<u32>, Option<u32>) {
        let w = self.melee_weapon(Some(weapon), None);
        (
            w.cutting.into(),
            w.relic.penetration(DamageType::Cut, 0, 0),
            w.relic.penetration(DamageType::Stab, 0, 0),
        )
    }

    /// The bashing skill that a blow with this thing uses.
    #[cfg(test)]
    pub(in crate::world) fn blow_skill(&self, item: Item) -> u8 {
        self.melee_weapon(Some(item), None).bash_skill
    }

    fn melee_weapon(
        &self,
        weapon: Option<Item>,
        profile: Option<&'a crate::MeleeAttack>,
    ) -> Weapon<'a> {
        let id = weapon.and_then(|k| self.preferred_gear_id(k));
        self.melee_weapon_at(weapon, profile, id)
    }

    /// Inspect a specific copy without equipping it or borrowing the wear
    /// and enchantments of a different weapon of the same kind.
    fn melee_weapon_at(
        &self,
        weapon: Option<Item>,
        profile: Option<&'a crate::MeleeAttack>,
        id: Option<u64>,
    ) -> Weapon<'a> {
        let current = self.martial_conditions_enabled();
        let mut condition_multiplier = 1.;
        if current {
            if self.working_arms() == 0 {
                condition_multiplier *= 0.1;
            }
            let stamina = self.survivor.expect("martial survivor").stamina;
            let maximum = self.stamina_max();
            if stamina < maximum / 4 {
                condition_multiplier *= 0.5 + 2. * (stamina as f32 / maximum as f32);
            }
        }
        let mut relic = self.relic_melee(id);
        let coated = self.in_wave(crate::world::gates::ITEMS_RELIC_ACTIVE)
            && id.is_some_and(|id| self.is_diamond_coated(id));
        if coated {
            relic.coat_with_diamond();
        }
        let Some(kind) = weapon else {
            let [bash, cutting, piercing] = if current {
                [0; 3]
            } else {
                self.unarmed_damage()
            };
            let unarmed = if current { self.unarmed_level() } else { 0 };
            return Weapon {
                profile: None,
                level: 0,
                attack_skill: self.bio_cqb_skill("unarmed", unarmed),
                bash_skill: self.bio_cqb_skill("unarmed", unarmed),
                cut_skill: if current {
                    self.cqb_skill("cutting")
                } else {
                    0
                },
                stab_skill: if current {
                    self.cqb_skill("stabbing")
                } else {
                    0
                },
                natural: if current {
                    self.natural_damage(false)
                } else {
                    Default::default()
                },
                condition_multiplier,
                relic,
                flaming: false,
                to_hit: 0,
                bash,
                piercing,
                edge: DamageType::Cut,
                cutting: cutting.saturating_add(
                    if !current && self.has_bionic("bio_razors") && self.gloves_instance().is_none()
                    {
                        if self.shield_instance().is_none() {
                            4
                        } else {
                            2
                        }
                    } else {
                        0
                    },
                ),
                unarmed: true,
                empty: true,
            };
        };
        let def = self.item_definition(kind).expect("weapon definition");
        // An extended CBM has no inventory copy. Use its BN attack
        // profile even when the optional physical attack selector is off.
        let implant = self.implant_weapon() == Some(kind);
        let profile = if implant {
            profile.or_else(|| {
                self.map
                    .catalog()
                    .definition_for_item(kind)?
                    .melee_attacks
                    .get("STRIKE")
            })
        } else {
            profile
        };
        let condition = id
            .filter(|_| !implant)
            .and_then(|id| self.weapon_condition(id));
        let level = condition.map_or(0, |state| state.level);
        let unarmed = def.flags.contains("UNARMED_WEAPON");
        let all = self.in_wave(crate::world::gates::ITEMS_WIELD_ANY);
        let skill = |id| {
            if all || profile.is_some() {
                self.skill(id)
            } else {
                0
            }
        };
        let bash_skill = if current && unarmed {
            self.unarmed_level()
        } else {
            skill(if unarmed { "unarmed" } else { "bashing" })
        };
        let cut_skill = skill("cutting");
        let stab_skill = skill("stabbing");
        // attack_statblock::melee_skill uses the last skill-bearing unit.
        let skill_of = |kind| match kind {
            DamageType::Bash => Some(bash_skill),
            DamageType::Cut => Some(cut_skill),
            DamageType::Stab => Some(stab_skill),
            _ => None,
        };
        let attack_skill = match profile {
            Some(p) => p.damage.iter().rev().find_map(|u| skill_of(u.kind)),
            None if !all => None,
            None if def.cutting > 0 => skill_of(def.edge_type()),
            None => (def.bashing > 0).then_some(bash_skill),
        }
        .unwrap_or(0);
        let cqb = |n| self.bio_cqb_skill("melee", n);
        Weapon {
            profile,
            level,
            attack_skill: cqb(attack_skill),
            bash_skill: cqb(bash_skill),
            cut_skill: cqb(cut_skill),
            stab_skill: cqb(stab_skill),
            to_hit: profile.map_or(def.to_hit, |a| a.to_hit),
            bash: profile.map_or_else(
                || condition.map_or_else(|| def.bashing_at_level(0), |state| state.bashing),
                |a| a.bash(def, level),
            ),
            edge: def.edge_type(),
            piercing: 0,
            cutting: {
                let cut = def.cutting_at_level(condition.map_or(0, |state| state.level));
                // BN adds the truncated bonus of `ITEM_DAMAGE_CUT` and `_STAB`.
                if coated {
                    cut + cut * 3 / 10
                } else {
                    cut
                }
            },
            unarmed,
            empty: false,
            natural: if current && unarmed {
                self.natural_damage(true)
            } else {
                Default::default()
            },
            condition_multiplier,
            relic,
            flaming: self.in_wave(crate::world::gates::COMBAT_FLAMING_WEAPONS)
                && def.flags.contains("FLAMING"),
        }
    }

    /// A kick can use the current weapon's accuracy and timing while dropping
    /// its physical damage. The style-level replacement happened before aiming.
    fn technique_weapon(
        &self,
        weapon: Weapon<'a>,
        technique: Option<&crate::Technique>,
    ) -> Weapon<'a> {
        if !weapon.empty
            && self.martial_conditions_enabled()
            && technique.is_some_and(|t| t.force_unarmed)
        {
            self.melee_weapon(None, None)
        } else {
            weapon
        }
    }

    fn melee_accuracy(&self, weapon: Weapon<'_>, buffs: &Bonuses, now: u64) -> f32 {
        let survivor = self.survivor.expect("combat survivor");
        self.accuracy_with(survivor.dexterity, weapon, buffs, now)
    }

    /// The accuracy with which the survivor would grab a weapon of this type
    /// (BN `try_disarm_npc` rolls with the weapon of the target).
    pub(in crate::world) fn grab_accuracy(&self, kind: Item, now: u64) -> f32 {
        let profile = self
            .map
            .catalog()
            .definition_for_item(kind)
            .and_then(|def| def.default_melee_attack());
        let buffs = self.martial_bonuses(self.weapon(), now);
        let dexterity = self.spell_survivor().expect("combat survivor").dexterity;
        self.accuracy_with(
            dexterity,
            self.melee_weapon(Some(kind), profile),
            &buffs,
            now,
        )
    }

    /// The weapon of a natural attack is what the style uses now, with the
    /// first of its attacks and the effective dexterity.
    pub(in crate::world) fn unbuffed_natural_accuracy(&self, now: u64) -> f32 {
        let item = self.martial_weapon(self.weapon());
        let profile = item
            .filter(|_| self.weapon_attacks_enabled())
            .and_then(|kind| self.map.catalog().definition_for_item(kind))
            .and_then(|def| def.default_melee_attack());
        let buffs = self.martial_bonuses(self.weapon(), now);
        let dexterity = self.spell_survivor().expect("combat survivor").dexterity;
        self.accuracy_with(dexterity, self.melee_weapon(item, profile), &buffs, now)
    }

    fn accuracy_with(&self, dexterity: u8, weapon: Weapon<'_>, buffs: &Bonuses, now: u64) -> f32 {
        let survivor = self.survivor.expect("combat survivor");
        let torso = self.clothing_encumbrance(BodyPart::Torso);
        let skill = if weapon.unarmed {
            weapon.bash_skill
        } else {
            weapon.attack_skill
        };
        (f32::from(dexterity) / 4.0
            + f32::from(survivor.melee) / 2.0
            + weapon.to_hit as f32
            + buffs.hit
            + f32::from(skill) / 3.
            // BN: far sight costs two points to hit up close.
            - if self.keen_senses() && self.farsighted() { 2. } else { 0. }
            - self.combat_accuracy_penalty(now)
            - self.timed_fight(now).hit)
            * (1.0 - torso as f32 / 100.).max(0.25)
    }

    /// Evaluate each candidate against this monster without consuming a
    /// combat roll. The BN expected damage cap favors accuracy against foes
    /// near death. Equal scores keep the first id in the ordered map.
    fn pick_melee_attack(
        &self,
        index: usize,
        technique: Option<&crate::Technique>,
        now: u64,
        buffs: &Bonuses,
        item: Option<Item>,
        distance: u16,
    ) -> Option<Weapon<'a>> {
        if !self.weapon_attacks_enabled()
            || !item
                .and_then(|i| self.item_definition(i))
                .is_some_and(|d| !d.melee_attacks.is_empty())
        {
            return Some(self.melee_weapon(item, None));
        }
        let target = &self.zombies[index];
        if distance > u16::from(self.reach()) {
            return None;
        }
        if let Some(profile) = self.selected_weapon_attack() {
            return profile
                .in_range(distance)
                .then(|| self.melee_weapon(item, Some(profile)));
        }
        let profile = self.monster_defenses(target);
        let stats = profile.as_deref();
        let dodge = if target.disabled_until() > now {
            0.
        } else {
            stats.map_or(0., |s| f64::from(self.monster_dodge(target, s.dodge, now)))
        };
        let mut best = None;
        let mut highest = -1.;
        for profile in self.weapon_attacks().filter(|a| a.in_range(distance)) {
            let candidate = self.melee_weapon(item, Some(profile));
            let technique = technique.filter(|t| {
                item.is_some_and(|kind| self.technique_profile(t, kind, Some(profile)))
                    && (!self.martial_techniques_enabled() || !t.effects.critical_only)
            });
            let damage = self
                .technique_weapon(candidate, technique)
                .roll(
                    self.survivor.expect("combat"),
                    false,
                    None,
                    stats,
                    technique,
                    buffs,
                )
                .iter()
                .map(|r| f64::from(r.dealt))
                .sum::<f64>();
            // Smooth normal CDF approximation, avoiding a platform-specific
            // erf dependency. Real attacks still use the existing normal roll.
            let z = f64::from(self.melee_accuracy(candidate, buffs, now)) - dodge / 5.;
            let chance = 0.5 * (1. + (0.7978845608 * (z + 0.044715 * z * z * z)).tanh());
            let score = chance * damage.min(2. + 1.1 * f64::from(target.hp));
            if score > highest {
                highest = score;
                best = Some(candidate);
            }
        }
        best
    }

    /// Average physical and elemental damage with the wielded copy's wear,
    /// current martial arts and no target armor or critical bonus.
    pub fn weapon_attack_damage(&self, id: &str) -> Option<Vec<DamageReport>> {
        let profile = self.weapon_attacks().find(|a| a.id == id)?;
        let technique = self.active_technique().filter(|t| {
            self.weapon()
                .is_some_and(|kind| self.technique_profile(t, kind, Some(profile)))
                && (!self.martial_techniques_enabled() || !t.effects.critical_only)
        });
        let weapon = self.melee_weapon(self.martial_weapon(self.weapon()), Some(profile));
        Some(self.technique_weapon(weapon, technique).roll(
            self.survivor?,
            false,
            None,
            None,
            technique,
            &self.current_bonuses(),
        ))
    }

    /// BN average mode uses the midpoint at each roll. No armor, critical hit
    /// or RNG draw is involved. A damaged physical weapon keeps its own level.
    pub fn combat_damage_for(&self, weapon: Option<Item>) -> u16 {
        self.average_swing(weapon)
            .iter()
            .fold(0_u16, |sum, row| sum.saturating_add(row.raw))
    }

    /// The same average, one row for each kind of damage.
    pub(in crate::world) fn average_swing(&self, weapon: Option<Item>) -> Vec<DamageReport> {
        let Some(survivor) = self.spell_survivor() else {
            return Vec::new();
        };
        let Some((used, technique, _)) = self.swing_against_a_person(weapon, None) else {
            return Vec::new();
        };
        used.roll(
            survivor,
            false,
            None,
            None,
            technique,
            &self.martial_bonuses(weapon, self.elapsed_moves),
        )
    }

    /// The attack of a blow at a resident. `reach` is the distance of a reach
    /// attack.
    pub(in crate::world) fn attack_on_a_person(
        &self,
        kind: Item,
        reach: Option<u16>,
    ) -> Option<&'a crate::MeleeAttack> {
        let usual = self.preview_weapon_attack(kind);
        match reach {
            Some(away) if self.selected_weapon_attack().is_none() => usual
                .filter(|a| a.in_range(away))
                .or_else(|| self.weapon_attacks().find(|a| a.in_range(away)))
                .or(usual),
            _ => usual,
        }
    }

    /// The item, attack and technique of a blow at a resident, so that the
    /// damage and the lesson agree. A reach attack has no technique.
    fn swing_against_a_person(
        &self,
        weapon: Option<Item>,
        reach: Option<u16>,
    ) -> Option<(Weapon<'a>, Option<&crate::Technique>, Option<Item>)> {
        // The hands can hold a garment or a pile of material, which BN swings
        // too. Only a preview of a thing that is not held has no blow.
        if weapon.is_some_and(|kind| self.weapon() != Some(kind) && self.grip_stats(kind).is_none())
        {
            return None;
        }
        let swung = self.martial_weapon(weapon);
        let profile = swung.and_then(|k| self.attack_on_a_person(k, reach));
        let technique = self.technique_for(weapon).filter(|_| reach.is_none());
        let technique = technique.filter(|t| {
            !self.martial_techniques_enabled()
                || !t.effects.critical_only
                    && swung.map_or(true, |kind| self.technique_profile(t, kind, profile))
        });
        let used = self.technique_weapon(self.melee_weapon(swung, profile), technique);
        Some((used, technique, swung))
    }

    /// The lesson of a blow that was made with `used` while `swung` was held.
    fn lesson_of(&self, used: Weapon<'_>, swung: Option<Item>) -> Lesson {
        let def = swung
            .filter(|_| !used.empty)
            .and_then(|item| self.item_definition(item));
        Lesson::of(def, used.profile)
    }

    /// The lesson of a blow at a resident, which is measured before it lands.
    pub(in crate::world) fn swing_lesson(
        &self,
        weapon: Option<Item>,
        reach: Option<u16>,
    ) -> Lesson {
        self.swing_against_a_person(weapon, reach)
            .map_or(Lesson::Unarmed, |(used, _, swung)| {
                self.lesson_of(used, swung)
            })
    }

    /// The survivor, or the mech that they pilot, against a hostile resident
    /// who dodges and wears armor: the report with its rolls and, on a hit,
    /// the swings.
    pub(in crate::world) fn swing_at_resident(
        &mut self,
        id: u32,
        reach: Option<u16>,
    ) -> (AttackReport, Vec<Swing>) {
        let now = self.elapsed_moves;
        if self.piloting_mech() {
            let mech = self.ridden_animal().expect("pilot");
            let def = mech.definition.expect("mech");
            let accuracy =
                mech.trained_melee(def.combat.melee_skill) + self.condition_hit(mech, now);
            let stats = mech.melee_stats();
            let size = def.combat.size_penalty;
            let attack = hit_roll(&mut self.combat_state().rolls, accuracy) as i32;
            let attacker = Combatant::Monster(def.id.clone());
            let bash = self.roll_melee_dice(stats);
            let report = self.face(id, attacker, attack, size, now);
            let swings = if report.result == HitResult::Hit {
                Swing::of_monster(Some(def), bash, false)
            } else {
                Vec::new()
            };
            return (report, swings);
        }
        let weapon = self.weapon();
        let survivor = self.spell_survivor().expect("combat survivor");
        let buffs = self.martial_bonuses(weapon, now);
        let Some((used, technique, _)) = self.swing_against_a_person(weapon, reach) else {
            let target = self.combatant(Target::Resident(id));
            return (
                AttackReport::new(Combatant::Player, target, -1, 0),
                Vec::new(),
            );
        };
        let technique = technique.cloned();
        let accuracy = self.melee_accuracy(used, &buffs, now);
        let attack = hit_roll(&mut self.combat_state().rolls, accuracy) as i32;
        let size = self.mounts.map_or(0, |_| self.rider_size().0);
        let mut report = self.face(id, Combatant::Player, attack, size, now);
        if report.result != HitResult::Hit {
            return (report, Vec::new());
        }
        // BN looks at the dodge again, after this one was spent.
        let dodge = (self.resident_agility(id, now) * 5.0).floor();
        let perception = self.perception();
        let mut rolls = self.combat_state().rolls;
        let clean = hit_roll(&mut rolls, accuracy) > dodge * 1.5;
        let crit = rolls.uniform() < critical_chance(survivor, perception, used, clean);
        if crit {
            report.result = HitResult::Critical;
        }
        let technique = technique.filter(|t| crit || !t.effects.critical_only);
        let swings = used.swings(survivor, crit, Some(&mut rolls), technique.as_ref(), &buffs);
        self.combat_state().rolls = rolls;
        (report, swings)
    }

    pub(in crate::world) fn stumble_cost(&self) -> u32 {
        let Some(item) = self.weapon_instance().and_then(|id| self.instance(id)) else {
            return 0;
        };
        let strength = self.spell_survivor().expect("combat survivor").strength;
        let (weight, volume) = self.dimensions(item);
        (volume / 125 + weight / (10_000 * u64::from(strength) + 13_000)).min(60) as u32
    }

    pub(in crate::world) fn combat_strike(
        &mut self,
        index: usize,
        cost: &mut u32,
        reach: bool,
    ) -> Outcome {
        let reach = reach && self.martial_conditions_enabled();
        let technique = self
            .active_technique()
            .filter(|_| !reach)
            .filter(|t| self.technique_target(t, index, self.elapsed_moves))
            .filter(|t| !t.effects.disarm || self.zombies[index].armed());
        self.strike_with_technique(
            index,
            technique,
            self.elapsed_moves,
            Some(cost),
            reach,
            None,
        )
    }

    /// BN `Character::reach_attack` forces `WHIP_DISARM` instead of picking a
    /// technique from the active style or weapon list.
    pub(in crate::world) fn whip_disarm_strike(&mut self, index: usize, cost: &mut u32) -> Outcome {
        let reach = self.martial_conditions_enabled();
        let technique = self
            .map
            .catalog()
            .technique("WHIP_DISARM")
            .filter(|_| self.zombies[index].armed());
        self.strike_with_technique(
            index,
            technique,
            self.elapsed_moves,
            Some(cost),
            reach,
            None,
        )
    }

    /// A sweep passes the distance at which it aimed at its target. Any other
    /// blow uses the present one.
    pub(in crate::world) fn strike_with_technique(
        &mut self,
        index: usize,
        technique: Option<&crate::Technique>,
        now: u64,
        cost: Option<&mut u32>,
        reach: bool,
        aimed: Option<u16>,
    ) -> Outcome {
        let p = self.zombies[index].position;
        let distance = aimed.unwrap_or_else(|| {
            let (x, y) = self.melee_delta(p);
            x.abs().max(y.abs()) as u16
        });
        let survivor = self.spell_survivor().expect("combat survivor");
        let buffs = self.martial_bonuses(self.weapon(), now);
        let swung = if reach {
            self.weapon()
        } else {
            self.martial_weapon(self.weapon())
        };
        let Some(weapon) = self.pick_melee_attack(index, technique, now, &buffs, swung, distance)
        else {
            return Outcome::Blocked;
        };
        let mut technique = technique.filter(|t| {
            self.weapon()
                .map_or(true, |kind| self.technique_profile(t, kind, weapon.profile))
        });
        let accuracy = self.melee_accuracy(weapon, &buffs, now);
        let mut rolls = self.combat_state().rolls;
        let target = &self.zombies[index];
        let kind = target.kind;
        let def = self.monster_definition(kind);
        let profile = self.monster_defenses(target);
        let stats = profile.as_deref();
        let penalty = stats.map_or(0, |s| i32::from(s.size_penalty));
        let stationary = def.is_some_and(|d| d.flags.contains("IMMOBILE"));
        let attack = (hit_roll(&mut rolls, accuracy) as i32)
            .saturating_sub(penalty)
            .saturating_add(if stationary { 40 } else { 0 });
        let dodge = self.dodge_roll_of(target, stats, now);
        let mut report = AttackReport::new(
            Combatant::Player,
            Combatant::Monster(kind.id().to_owned()),
            attack,
            dodge,
        );
        if let Some(profile) = weapon.profile {
            report.weapon_attack = Some(crate::WeaponAttackUse {
                id: profile.id.clone(),
                weapon: self
                    .item_id(self.weapon().expect("profiled weapon"))
                    .to_owned(),
                range: distance,
            });
        }
        let mut extra = Vec::new();
        let mut combo = Combo::default();
        let mut blasts = Default::default();
        let primary = cost.is_some();
        // What the blow was made with: a kick drops the weapon.
        let mut used = weapon;
        // A throw writes its records during the blow. The blow goes before them.
        let records = self.combat_report().map_or(0, |log| log.attacks.len());
        let stood = self.player;
        let target_slot = self.zombies[index].spawn_index;
        let mut thrown = false;
        self.mark_struck(index);
        let outcome = if report.result == HitResult::Hit {
            let clean = hit_roll(&mut rolls, accuracy) > dodge as f32 * 1.5;
            let chance = critical_chance(survivor, self.perception(), weapon, clean);
            let crit = rolls.uniform() < chance;
            if crit {
                report.result = HitResult::Critical;
            }
            if self.martial_selection_enabled() && primary && !reach {
                technique = if self.automatic_techniques() {
                    self.pick_technique(
                        crate::world::martial::Trigger::Strike { critical: crit },
                        index,
                        now,
                        weapon.profile,
                        &mut rolls,
                    )
                } else {
                    technique.filter(|t| {
                        t.permits_hit(crit) && self.valid_for_strike(t, index, now, weapon.profile)
                    })
                };
            }
            // The counter was chosen with critical_hit=false before it was
            // forced. Its own critical roll still increases the base damage.
            let active = technique
                .filter(|t| self.martial_selection_enabled() || crit || !t.effects.critical_only);
            if primary {
                if let Some(area) = active.and_then(|t| t.effects.area) {
                    extra = self.area_targets(index, area);
                }
            }
            if self.martial_techniques_enabled() {
                report.technique = active.map(|t| t.id.clone());
            }
            used = self.technique_weapon(weapon, active);
            let mut swings = used.swings(survivor, crit, Some(&mut rolls), active, &buffs);
            let shock = self.shock_swing(&mut swings, false);
            report.damage = Weapon::resolve_swings(swings, stats);
            if def.is_some_and(|d| d.flags.contains("PLASTIC")) {
                let bash = &mut report.damage[0];
                bash.dealt /= 2 + rolls.below(3) as u16;
                bash.blocked = bash.raw - bash.dealt;
            }
            // BN redirects every melee attack of a mech pilot, counters
            // included, to the mech (`melee.cpp:1547`).
            let credit = if self.piloting_mech() {
                crate::world::death::KillCredit::Shared
            } else {
                crate::world::death::KillCredit::Survivor
            };
            let outcome = self.land_blow(index, crate::world::mood::Culprit::Character, |world| {
                if let Some(t) = active.filter(|t| world.throws(index, t)) {
                    thrown = true;
                    world.throwing_blow(
                        index,
                        &mut report,
                        super::knockback::ThrowingBlow {
                            technique: t,
                            now,
                            primary,
                            credit,
                            natural: primary,
                        },
                        &mut combo,
                        &mut rolls,
                        &mut blasts,
                    )
                } else {
                    // Only the blow that the survivor paid for brings fangs and
                    // horns along, not a counter or a sweep.
                    if primary && world.natural_body() {
                        let accuracy = world.natural_accuracy(now);
                        combo = world.natural_strikes(index, accuracy, dodge, &mut rolls);
                    }
                    world.damage_with_combo(index, &mut report, &combo, credit, &mut blasts)
                }
            });
            // A lethal throw cancels the follow-up blow and clears its rows.
            if let Some(cost) =
                shock.filter(|_| outcome != Outcome::Blocked && !report.damage.is_empty())
            {
                self.finish_shock(cost, &report, Some(target_slot));
            }
            outcome
        } else {
            if self.martial_selection_enabled() && primary && !reach {
                technique = None;
                report.technique = self.miss_recovery().map(|t| t.id.clone());
            }
            self.last_target = Some(kind);
            Outcome::Missed
        };
        if matches!(outcome, Outcome::Hit | Outcome::Killed) {
            let dealt = report.damage.iter().map(|row| u32::from(row.dealt)).sum();
            self.artifact_sap_life(dealt);
        }
        if outcome == Outcome::Hit && !thrown && self.contacts_enabled() && used.empty {
            let sharp = report
                .damage
                .iter()
                .any(|row| row.dealt > 0 && matches!(row.kind, DamageType::Cut | DamageType::Stab));
            self.poisonous_hit(self.zombies[index].spawn_index, sharp);
        }
        if outcome == Outcome::Hit && !thrown {
            if let Some(t) = technique.filter(|t| {
                self.martial_selection_enabled()
                    || !t.effects.critical_only
                    || report.result == HitResult::Critical
            }) {
                if self.advanced_tactics_enabled() {
                    self.martial_effects(index, t.effects, now, &mut rolls);
                }
                if self.martial_selection_enabled() && t.selection.side_switch {
                    self.switch_side(index);
                }
                self.martial_knockback(index, t.knockback);
            }
        }
        // Failed death-drop placement rolls back the attack and its random draws.
        let mut performed_cost = 0_i32;
        if outcome != Outcome::Blocked {
            // A discounted sweep must not discount an ordinary attack when the
            // target stood up, the chosen attack lacks damage, or the crit failed.
            let completion = if let Some(cost) = cost {
                if self.martial_techniques_enabled() {
                    let rate = technique
                        .filter(|t| {
                            self.martial_selection_enabled()
                                || !t.effects.critical_only
                                || report.result == HitResult::Critical
                        })
                        .map_or(100, |t| t.cost_percent);
                    *cost = self.attack_cost_at_rate(swung, rate);
                    if self.martial_selection_enabled() && outcome == Outcome::Missed {
                        if swung.is_some() {
                            *cost = cost.saturating_add(self.stumble_cost());
                        }
                        if report.technique.is_some() {
                            *cost = (*cost / 2).max(1);
                        }
                    }
                }
                performed_cost = *cost as i32;
                now.saturating_add(u64::from(self.elapsed_cost(*cost)))
            } else {
                now
            };
            // The fangs and horns teach before the blow does, as in BN.
            if combo.landed {
                self.practice("unarmed", combo.practice, 10);
            }
            let lesson = self.lesson_of(used, swung);
            if outcome == Outcome::Missed {
                self.practice_swing(lesson, false);
                self.trigger_buffs(BuffEvent::Miss, now, completion);
            } else {
                // game::on_move_effects, after a throw that took the survivor along.
                if self.player != stood {
                    self.trigger_buffs(BuffEvent::Move, now, completion);
                }
                self.trigger_buffs(BuffEvent::Hit, now, completion);
                // The extra targets of a sweep teach first, as in BN.
                if extra.is_empty() {
                    self.practice_swing(lesson, true);
                }
                if report.result == HitResult::Critical {
                    self.trigger_buffs(BuffEvent::Critical, now, completion);
                }
                if outcome == Outcome::Killed {
                    self.trigger_buffs(BuffEvent::Kill, now, completion);
                }
            }
            self.trigger_buffs(BuffEvent::Attack, now, completion);
            let state = self.combat_state();
            state.rolls = rolls;
            let landed = combo
                .reports
                .iter()
                .filter(|r| r.result == HitResult::Hit)
                .count();
            let performed_technique = report.technique.clone();
            // BN makes the natural attacks before the damage of the blow.
            if thrown {
                let log = state.report.get_or_insert_with(Default::default);
                let mut at = records.min(log.attacks.len());
                for natural in combo.reports {
                    log.attacks.insert(at, natural);
                    at += 1;
                }
                log.attacks.insert(at, report);
            } else {
                for natural in combo.reports {
                    state.record(natural);
                }
                state.record(report);
            }
            blasts.resolve(self);
            // Each natural hit can shock or splash, as the main blow does.
            for _ in 0..landed {
                if self.hp > 0 {
                    self.contact_retaliation(reach);
                }
            }
            if !extra.is_empty() {
                if self.hp > 0 {
                    self.additional_strikes(&extra);
                }
                if outcome != Outcome::Missed {
                    self.practice_swing(lesson, true);
                }
            }
            let target_id = kind.id();
            let hit = outcome != Outcome::Missed;
            if hit {
                if let Some(tech) = performed_technique {
                    self.lua_performed_technique(
                        Some(target_slot),
                        &tech,
                        target_id,
                        performed_cost,
                    );
                }
                if self.hp > 0 {
                    self.trigger_hit_you_effects(target_slot, p);
                }
            }
            self.lua_melee_attacked(Some(target_slot), "avatar", target_id, hit);
        }
        outcome
    }

    /// Melee, projectiles and explosions use the same HP, loot and wound rules.
    pub(in crate::world) fn damage_monster(
        &mut self,
        index: usize,
        report: &mut AttackReport,
        blasts: &mut crate::world::ranged::BlastQueue,
    ) -> Outcome {
        let credit = crate::world::death::KillCredit::Survivor;
        self.damage_monster_as(index, report, credit, blasts)
    }

    pub(in crate::world) fn damage_monster_as(
        &mut self,
        index: usize,
        report: &mut AttackReport,
        credit: crate::world::death::KillCredit,
        blasts: &mut crate::world::ranged::BlastQueue,
    ) -> Outcome {
        let previous = self.zombies[index].burning_until();
        let flared = self.flare_monster(index, report);
        let result = self.damage_monster_bare(index, report, credit, blasts);
        if flared && result == Outcome::Blocked {
            self.zombies[index].timers.burning_until = previous;
        }
        result
    }

    /// The blow without any fire of its own: the shock of an EMP.
    pub(in crate::world) fn damage_monster_bare(
        &mut self,
        index: usize,
        report: &mut AttackReport,
        credit: crate::world::death::KillCredit,
        blasts: &mut crate::world::ranged::BlastQueue,
    ) -> Outcome {
        let damage = report.impact_damage();
        let slot = self.zombies[index].spawn_index;
        report.cap_damage(self.zombies[index].hp);
        let result = self.strike_as(index, damage, credit, blasts);
        if result == Outcome::Hit {
            self.bleed_from_hit(index, &report.damage);
            if matches!(credit, crate::world::death::KillCredit::Survivor) {
                let origin = super::reactions::HitOrigin {
                    at: self.player,
                    is_player: true,
                    target: Some(super::Target::Player),
                };
                self.monster_hit_reaction(slot, origin, damage, false, self.elapsed_moves);
            }
        }
        result
    }

    /// The natural attacks and then the blow, committed as one loss of health
    /// so that a refused death drop takes back all of them.
    pub(super) fn damage_with_combo(
        &mut self,
        index: usize,
        report: &mut AttackReport,
        combo: &Combo,
        credit: crate::world::death::KillCredit,
        blasts: &mut crate::world::ranged::BlastQueue,
    ) -> Outcome {
        if combo.reports.is_empty() {
            return self.damage_monster_as(index, report, credit, blasts);
        }
        let hp = self.zombies[index].hp;
        let left = hp - combo.damage.min(u32::from(hp)) as u16;
        let previous = self.zombies[index].burning_until();
        // A target that fangs or horns have killed takes nothing from the blow.
        let flared = left > 0 && self.flare_monster(index, report);
        let damage = combo
            .damage
            .saturating_add(if left > 0 { report.impact_damage() } else { 0 });
        report.cap_damage(left);
        let result = self.strike_as(index, damage, credit, blasts);
        if flared && result == Outcome::Blocked {
            self.zombies[index].timers.burning_until = previous;
        }
        if result == Outcome::Hit {
            for natural in &combo.reports {
                self.bleed_from_hit(index, &natural.damage);
            }
            self.bleed_from_hit(index, &report.damage);
        }
        result
    }

    pub(in crate::world) fn damage_monster_rows(
        &mut self,
        index: usize,
        damage: u32,
        rows: &[DamageReport],
    ) -> Outcome {
        let mut blasts = Default::default();
        let result = self.strike_in(index, damage, &mut blasts);
        if result == Outcome::Hit {
            self.bleed_from_hit(index, rows);
        }
        blasts.resolve(self);
        result
    }

    /// Apply bleeding after HP loss, independently of who landed the hit.
    pub(in crate::world) fn bleed_from_hit(&mut self, index: usize, rows: &[DamageReport]) {
        if self
            .monster_definition(self.zombies[index].kind)
            .is_some_and(|def| def.combat.can_bleed)
        {
            let rules = self.map.catalog().injury_rules();
            let target = &mut self.zombies[index];
            for row in rows {
                for _ in 0..bleeds(row.kind, row.dealt) {
                    let seconds = 4 * (1 + self.injury_rolls.below(u64::from(row.dealt)) as u32);
                    rules.add_bleed(&mut target.bleeding, &mut target.bleed_seconds, seconds);
                }
            }
        }
    }

    /// Only actors bleeding at the start of this turn take a check.
    pub(in crate::world) fn advance_monster_bleeding(&mut self, turn: u64) {
        let rules = self.map.catalog().injury_rules();
        for slot in self.affected_monsters(|m| m.bleeding > 0) {
            let Some(index) = self.monster_index(slot) else {
                continue;
            };
            let actor = &mut self.zombies[index];
            let lose_hp = self
                .injury_rolls
                .below((9 / u64::from(actor.bleeding)).max(1))
                == 0;
            rules.decay_bleed(&mut actor.bleeding, &mut actor.bleed_seconds, turn);
            if lose_hp {
                // BN's bleeding has no source: nobody is the killer.
                let credit = crate::world::death::KillCredit::Shared;
                self.apply_monster_hit(index, 3, credit);
            }
        }
    }

    fn on_melee_block(&mut self, index: usize, now: u64, remote: bool) {
        let (source_slot, source) = self
            .zombies
            .get(index)
            .map(|m| (Some(m.spawn_index), m.kind.id().to_owned()))
            .unwrap_or_default();
        let blocked = f64::from(self.last_hit_blocked());
        self.lua_creature_blocked(source_slot, &source, "torso", blocked);
        self.trigger_buffs(BuffEvent::Block, now, now);
        if !remote {
            self.counterattack(index, now, false);
        }
    }

    /// Current dodge in skill points, before the combat roll's factor of five.
    /// Inspecting the survivor never advances the turn's dodge counter.
    pub fn effective_dodge(&self) -> f32 {
        self.dodge_at(self.elapsed_moves(), &self.current_bonuses())
            .unwrap_or_default()
    }

    pub(in crate::world) fn survivor_avoidance(&mut self, now: u64, buffs: &Bonuses) -> f32 {
        let Some(dodge) = self.dodge_at(now, buffs) else {
            return 0.;
        };
        let state = self.combat_state();
        let turn = now / u64::from(MOVES_PER_TURN);
        if state.dodge_turn != turn {
            state.dodge_turn = turn;
            state.dodges = 0;
        }
        dodge
    }

    fn dodge_at(&self, now: u64, buffs: &Bonuses) -> Option<f32> {
        // Sleeping survivors cannot dodge or start a new set of dodges.
        if self.sleep_rules() && self.in_sleep_state() {
            return None;
        }
        let survivor = self.spell_survivor()?;
        // A mounted survivor takes the ordinary dodge roll. Apply the
        // rider penalty before low stamina and repeated dodge reductions.
        let agility = (f32::from(survivor.dexterity) / 4.0
            + buffs.dodge
            + f32::from(self.cqb_skill("dodge"))
            + self.mutation_effects().dodge_modifier
            - self.mounted_dodge_penalty() as f32
            - self.combat_accuracy_penalty(now)
            - self.dodge_burden()
            - self.timed_fight(now).dodge)
            .max(0.)
            * (survivor.stamina_ratio(self.stamina_max()) * 2.0).min(1.0)
            * self.held_dodge(now);
        let agility = agility * self.skate_dodge_factor();
        let bonus_dodge = self.relic_bonus_dodges();
        let spent = self
            .combat_rules
            .as_ref()
            .filter(|state| state.dodge_turn == now / u64::from(MOVES_PER_TURN))
            .map_or(0, |state| state.dodges)
            .saturating_sub((buffs.dodges + bonus_dodge).max(0) as u32);
        Some((agility - 2.0 * spent as f32).max(0.0))
    }

    /// BN `Character::get_dodge`: skates divide dodge by 2 for skaters, else 5.
    fn skate_dodge_factor(&self) -> f32 {
        if !self.in_wave(crate::world::gates::SM_SKATE_BALANCE) {
            return 1.0;
        }
        let skates = self.wears_flag("ROLLER_INLINE")
            || self.wears_flag("ROLLER_QUAD")
            || self.wears_flag("ROLLER_ONE");
        if !skates {
            return 1.0;
        }
        let skater = self.has_mutation("PROF_SKATER")
            || self.training().is_some_and(|t| t.has_trait("PROF_SKATER"));
        if skater {
            0.5
        } else {
            0.2
        }
    }

    /// BN `Character::on_hit` (`src/character.cpp:10171-10198`): wearing
    /// `REQUIRES_BALANCE` footwear or standing on a `SEAT_REQUIRES_BALANCE`
    /// vehicle part can knock the survivor down (and fling from the vehicle)
    /// ignoring throw immunity.
    pub(in crate::world) fn check_balance_on_hit(
        &mut self,
        now: u64,
        projectile: bool,
        attacker: Combatant,
    ) {
        if projectile
            || !self.in_wave(crate::world::gates::SM_SKATE_BALANCE)
            || self.hp == 0
            || !self.has_combat_effects()
            || self.downed_at(now)
        {
            return;
        }
        let in_skater_vehicle =
            self.in_vehicle() && self.vehicle_mount_flag(self.player, "SEAT_REQUIRES_BALANCE");
        if !self.wears_flag("REQUIRES_BALANCE") && !in_skater_vehicle {
            return;
        }
        let mut rolls: i32 = 4;
        if self.wears_flag("ROLLER_ONE") && !in_skater_vehicle {
            rolls += 2;
        }
        if self.has_mutation("PROF_SKATER")
            || self.training().is_some_and(|t| t.has_trait("PROF_SKATER"))
        {
            rolls -= 1;
        }
        if self.has_mutation("DEFT") || self.training().is_some_and(|t| t.has_trait("DEFT")) {
            rolls -= 1;
        }
        let Some(s) = self.spell_survivor() else {
            return;
        };
        let stability = f32::from(self.cqb_skill("melee"))
            + f32::from(s.strength)
            + f32::from(self.perception()) / 3.0
            + f32::from(s.dexterity) / 4.0;
        let rolled: u64 = (0..rolls.max(0))
            .map(|_| 1 + self.combat_state().rolls.below(10))
            .sum();
        if stability < rolled as f32 {
            self.tell_news(crate::WorldNews::LostBalance { who: None });
            if in_skater_vehicle {
                self.fling_for_balance(Target::Player, now, attacker);
            }
            self.force_downed_silent(now, 2);
        }
    }

    /// BN takes a quarter of the dodge for each monster that holds on.
    fn held_dodge(&self, now: u64) -> f32 {
        if !self.contacts_enabled() {
            return 1.;
        }
        (1. - 0.25 * self.holders(now) as f32).max(0.)
    }

    /// An ally's blow uses creature armor and dodge. A kill belongs to
    /// the creature, so it cannot complete the survivor's personal hunt.
    pub(in crate::world) fn ally_strike(&mut self, index: usize, enemy: usize, now: u64) {
        let actor = &self.zombies[index];
        let kind = actor.kind;
        let def = self.monster_definition(kind);
        let accuracy = def.map_or(0.0, |d| actor.trained_melee(d.combat.melee_skill))
            + self.condition_hit(actor, now);
        let stats = actor.melee_stats();
        let disarmed = actor.disarmed();
        let roll = hit_roll(&mut self.combat_state().rolls, accuracy) as i32;
        let target = &self.zombies[enemy];
        let defenses = self.monster_defenses(target);
        let penalty = defenses.as_ref().map_or(0, |s| i32::from(s.size_penalty));
        let fights = self.faction_fights();
        // Creature::deal_melee_attack finds an immobile target an easy one.
        let helpless = fights && target.has_monster_flag("IMMOBILE");
        let mut report = AttackReport::new(
            Combatant::Monster(kind.id().to_owned()),
            Combatant::Monster(target.kind.id().to_owned()),
            roll.saturating_sub(penalty)
                .saturating_add(if helpless { 40 } else { 0 }),
            self.dodge_roll_of(target, defenses.as_deref(), now),
        );
        report.unseen_attacker = self.attacker_unseen(self.zombies[index].position);
        // BN tells nothing of a blow by a monster that is out of sight.
        let untold = fights && report.unseen_attacker;
        let before = self.combat_report().map_or(0, |log| log.attacks.len());
        let bash = self.roll_melee_dice(stats);
        if report.result == HitResult::Hit {
            let units = creature_damage(def, bash, disarmed);
            let victim = self.zombies[enemy].spawn_index;
            self.resolve_creature_damage(enemy, report, super::Impact::ordinary(&units));
            let venomous = def.filter(|_| self.contacts_enabled());
            if let Some(def) = venomous {
                let struck = self.struck_since(before);
                self.venomous_ally_blow(def, struck, victim);
            }
        } else {
            self.combat_state().record(report);
        }
        if untold {
            self.forget_attack(before);
        }
    }

    /// Drop one record. A report without any entry does not exist.
    fn forget_attack(&mut self, index: usize) {
        let state = self.combat_state();
        if let Some(log) = &mut state.report {
            log.attacks.truncate(index);
            if log.attacks.is_empty() && log.armor_damage.is_empty() {
                state.report = None;
            }
        }
    }

    pub(in crate::world) fn monster_strike(
        &mut self,
        index: usize,
        now: u64,
        special: Option<crate::SpecialAttack>,
    ) -> bool {
        let actor = &self.zombies[index];
        let kind = actor.kind;
        let stats = actor.melee_stats();
        let disarmed = actor.disarmed();
        use crate::SpecialAttack::*;
        let projectile = matches!(special, Some(Acid | Boomer));
        let (dx, dy) = self.melee_delta(actor.position);
        let beside = dx.abs().max(dy.abs()) <= 1;
        let remote = projectile || !beside;
        let def = self.monster_definition(kind);
        let teaches = self.combat_practice_enabled();
        // Read before a counter can remove the attacker.
        let slot = actor.spawn_index;
        let plain = def.map_or(0, |d| d.combat.melee_skill);
        let trained = actor.trained_melee(plain);
        // Only the mech has the upper-case SMASH, which no table of attacks
        // declares yet.
        let hydraulic = special == Some(Smash)
            && def.is_some_and(|d| {
                d.tactics.declared.contains_key("SMASH")
                    || d.tactics.declared.is_empty() && d.flags.contains("RIDEABLE_MECH")
            });
        let contact = Contact::of(special, hydraulic);
        let profile = special.and_then(|k| def?.tactics.profiles.get(&k));
        let accuracy = profile.and_then(|p| p.accuracy).map_or_else(
            || def.map_or(0.0, |d| actor.trained_melee(d.combat.melee_skill)),
            f32::from,
        );
        // The hit bonus of the states counts where BN asks `get_hit`: for an
        // ordinary blow and its coded specials, not for a data attack.
        let coded = match special {
            None | Some(Grab | GrabDrag | RangedPull | Lunge | Tazer) => true,
            // The data attack `smash` has a profile, the coded `SMASH` none.
            Some(Smash) => profile.is_none(),
            Some(_) => false,
        };
        let accuracy = accuracy
            + if coded {
                self.condition_hit(actor, now)
            } else {
                0.
            };
        let aimed_mount = (special.is_none() || projectile) && self.targets_mount(index, now);
        let buffs = self.martial_bonuses(self.weapon(), now);
        let avoidance = self.survivor_avoidance(now, &buffs) * 5.0;
        let dodge = avoidance as i32;
        let attack = hit_roll(&mut self.combat_state().rolls, accuracy) as i32;
        let mut report = AttackReport::incoming(kind, attack, dodge);
        if projectile {
            report.source = super::AttackSource::Projectile;
        }
        if aimed_mount {
            self.direct_mount_attack(&mut report, now);
        }
        report.unseen_attacker = self.attacker_unseen(self.zombies[index].position);
        let hits_mount = matches!(report.defender, Combatant::Monster(_));
        let aimed = !hits_mount && (!aimed_mount || projectile);
        if aimed {
            self.mark_struck(index);
        }
        // BN on_dodge. Its spread is cut towards zero, so a tie is both a
        // dodge and a hit. The older rule rounded the dodge first.
        let evaded = aimed
            && match contact {
                Contact::Contest if teaches => (attack as f32 - avoidance) < 1.0,
                Contact::Exclusive { .. } if teaches => report.result != HitResult::Hit,
                Contact::Always if teaches => true,
                _ => attack <= dodge,
            };
        if evaded {
            let state = self.combat_state();
            state.dodges = state.dodges.saturating_add(1);
        }
        // BN rolls monster damage even when the attack misses.
        let bash = self.roll_melee_dice(stats);
        // The buffs and the counter hang on the same event as the lesson.
        let event = teaches && contact != Contact::Silent;
        // BN tests the counter by distance, also for bile.
        let bile = event && special == Some(Boomer) && beside;
        // BN's `on_dodge` does not ask for sleep. Without that event a roll of
        // zero against no dodge reads as a dodge; a sleeper makes no move of it.
        let dodged = if event {
            evaded
        } else {
            !hits_mount
                && report.result == HitResult::Dodge
                && !(self.sleep_rules() && self.in_sleep_state())
        };
        if report.result != HitResult::Hit {
            self.combat_state().record(report);
            let (source_slot, source) = self
                .zombies
                .get(index)
                .map(|m| (Some(m.spawn_index), m.kind.id().to_owned()))
                .unwrap_or_default();
            if dodged {
                self.lua_creature_dodged(source_slot, &source, 0);
                if event {
                    self.practice_dodge(contact.dodged(plain, trained));
                }
                self.trigger_buffs(BuffEvent::Dodge, now, now);
            }
            if dodged && (!remote || bile) {
                self.counterattack(index, now, true);
            }
            self.lua_melee_attacked(source_slot, &source, "avatar", false);
            return false;
        }
        // A tie, or bile that hit: BN dodges first and then goes on.
        let (mut index, mut remote) = (index, remote);
        if event && dodged {
            self.practice_dodge(contact.dodged(plain, trained));
            self.trigger_buffs(BuffEvent::Dodge, now, now);
            if !remote || bile {
                self.counterattack(index, now, true);
                match self.zombies.binary_search_by_key(&slot, |m| m.spawn_index) {
                    Ok(found) => index = found,
                    // Its blow still lands.
                    Err(_) => remote = true,
                }
            }
        }
        let part = (!hits_mount).then(|| {
            if let Some(p) = profile.filter(|p| !p.parts.is_empty()) {
                let total = p.parts.iter().map(|(_, n)| u64::from(*n)).sum();
                let mut pick = self.combat_state().rolls.below(total);
                p.parts
                    .iter()
                    .find_map(|&(part, weight)| {
                        if pick < u64::from(weight) {
                            return Some(part);
                        }
                        pick -= u64::from(weight);
                        None
                    })
                    .expect("positive part weights")
            } else {
                self.roll_hit_part()
            }
        });
        // The damage before armour and before rounding, times 100.
        let mut scaled = None;
        let units = if let Some(p) = profile.filter(|p| !p.damage.is_empty()) {
            let [lo, hi] = p.scale;
            let percent = lo + self.combat_state().rolls.below(1 + u64::from(hi - lo)) as u16;
            let sum: u64 = p.damage.iter().map(|u| u64::from(u.amount)).sum();
            scaled = Some(sum * u64::from(percent));
            p.damage
                .iter()
                .copied()
                .map(|mut unit| {
                    unit.amount = (u32::from(unit.amount) * u32::from(percent) / 100)
                        .min(u32::from(u16::MAX)) as u16;
                    unit
                })
                .collect()
        } else {
            match special {
                Some(Boomer | RangedPull | GrabDrag) => vec![],
                // BN only takes hold here. An ordinary blow follows.
                Some(Grab) if teaches => vec![],
                Some(Tazer) => vec![crate::DamageUnit {
                    kind: DamageType::Electric,
                    amount: 1 + self.combat_state().rolls.below(5) as u16,
                    penetration: 0,
                }],
                Some(Lunge) => vec![crate::DamageUnit {
                    kind: DamageType::Bash,
                    amount: 3 + self.combat_state().rolls.below(5) as u16,
                    penetration: 0,
                }],
                Some(crate::SpecialAttack::Acid | crate::SpecialAttack::AcidBarf) => {
                    vec![crate::DamageUnit {
                        kind: DamageType::Acid,
                        amount: if projectile {
                            5
                        } else {
                            5 + self.combat_state().rolls.below(8) as u16
                        },
                        penetration: 0,
                    }]
                }
                Some(crate::SpecialAttack::Smash) => vec![crate::DamageUnit {
                    kind: DamageType::Bash,
                    amount: 15 + self.combat_state().rolls.below(16) as u16,
                    penetration: 0,
                }],
                Some(crate::SpecialAttack::Scratch) => vec![crate::DamageUnit {
                    kind: DamageType::Cut,
                    amount: 8,
                    penetration: 0,
                }],
                Some(crate::SpecialAttack::Bite) => vec![crate::DamageUnit {
                    kind: DamageType::Stab,
                    amount: bash.max(1),
                    penetration: 0,
                }],
                _ => creature_damage(def, bash, disarmed),
            }
        };
        let Some(part) = part else {
            self.resolve_mount_damage(report, units);
            return false;
        };
        // BN's block_hit grants ongethit before checking the guard budget.
        // A new bonus can therefore protect against the triggering blow.
        let equipment_blocks = self.equipment_blocks_enabled();
        // JSON monster attack actors and shocks deal damage directly.
        // GRAB follows its grapple with an ordinary melee attack.
        let blockable_melee =
            special.is_none() || special == Some(Grab) && stats.melee_dice > 0 && !teaches;
        let buffs = if equipment_blocks && blockable_melee && !self.in_sleep_state() {
            self.trigger_buffs(BuffEvent::GetHit, now, now);
            self.martial_bonuses(self.weapon(), now)
        } else {
            buffs
        };
        let guard = if !equipment_blocks || blockable_melee || special == Some(Acid) {
            self.incoming_guard(now, part, &units, &buffs, projectile)
        } else {
            Default::default()
        };
        let part = guard.target(part);
        let melee_guard = guard.melee();
        // A parry can trigger a riposte even if it prevents no damage.
        // Keep the incoming hit even if the riposte removes the attacker.
        if equipment_blocks && melee_guard {
            self.on_melee_block(index, now, remote);
        }
        let before = self.damage_taken;
        let hundredths = scaled.unwrap_or_else(|| {
            let whole: u64 = units.iter().map(|u| u64::from(u.amount)).sum();
            whole * 100
        });
        let struck = self.resolve_impact_struck(
            report,
            part,
            super::Impact::ordinary(&units),
            def.is_some_and(|d| d.flags.contains("BLEED")),
            profile.map(|p| p.armor_percent),
            guard,
        );
        let dealt = struck.total;
        let ordinary = matches!(special, None | Some(Grab));
        if let Some(def) = def.filter(|_| ordinary && self.contacts_enabled()) {
            let recorded = self.last_attack_index();
            let taken = self.venomous_blow(def, struck, part, now);
            self.note_effects(recorded, taken);
        }
        if self.in_wave(crate::world::gates::ITEMS_BUTCHERY_YIELDS)
            && def.is_some_and(|d| d.flags.contains("IRRADIATED") && irradiates(d, special))
        {
            self.expose_to_strike(hundredths, dealt > 0);
        }
        if special == Some(crate::SpecialAttack::Bite) && self.damage_taken > before {
            self.infect_bite(part);
        }
        if self.damage_taken > before {
            if let (Some(kind), Some(p)) = (special, profile) {
                self.contact_effects(kind, p, part, now);
            }
        }
        if !equipment_blocks {
            if self.damage_taken > before {
                self.trigger_buffs(BuffEvent::GetHit, now, now);
            }
            if melee_guard && self.last_hit_blocked() > 0 {
                self.on_melee_block(index, now, remote);
            }
        }
        // BN calls on_hit after everything that the attack itself does.
        self.artifact_snakes(u32::from(self.damage_taken.saturating_sub(before)));
        if teaches {
            self.practice_failed_dodge(contact.struck(trained));
        }
        let (source_slot, source) = self
            .zombies
            .get(index)
            .map(|m| (Some(m.spawn_index), m.kind.id().to_owned()))
            .unwrap_or_default();
        self.lua_melee_attacked(source_slot, &source, "avatar", true);
        self.check_balance_on_hit(now, projectile, Combatant::Monster(source));
        // A grab has its own follow-up blow. A taser deals damage directly.
        if !projectile && special != Some(Tazer) && !units.is_empty() {
            self.shock_monster_attacker(slot);
        }
        if !projectile && self.hp > 0 {
            self.trigger_hit_me_effects(slot);
        }
        true
    }

    /// The ordinary blow that BN makes after it has taken hold, with its own
    /// roll. Its result does not change the hold.
    pub(in crate::world) fn blow_after_grab(&mut self, slot: usize, now: u64) {
        if !self.combat_practice_enabled() || self.hp == 0 {
            return;
        }
        if let Ok(index) = self.zombies.binary_search_by_key(&slot, |m| m.spawn_index) {
            if self.zombies[index].melee_stats().melee_dice > 0 {
                self.monster_strike(index, now, None);
            }
        }
    }
}

/// BN irradiates after an ordinary melee attack and after a melee actor of
/// JSON. The other attacks in C++ deal their damage by themselves.
pub(super) fn irradiates(
    def: &crate::MonsterDefinition,
    special: Option<crate::SpecialAttack>,
) -> bool {
    use crate::SpecialAttack::*;
    let Some(special) = special else {
        return true;
    };
    match special {
        Grab | Bite | Scratch | HulkSwing | HulkLift | Impale | LesserImpale | Slam | Inject
        | Sting | Tentacle | LongSwipe | Stretch | CutThroat | Stagger | Dropkick | Execute => true,
        Smash => def.tactics.declared.contains_key("smash"),
        Shriek | ShriekAlert | Howl | Rattle | ShriekStun | Leap | Lunge | Acid | AcidAccurate
        | AcidBarf | SpitSap | Boomer | Tazer | RangedPull | GrabDrag => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bare fist without skill has a weapon chance of 50% and a skill chance
    /// of 25%. Compare the total with BN, where the chance from dexterity and
    /// perception stops at 100%. Higher abilities then change nothing.
    #[test]
    fn critical_chance_stops_growing_with_the_abilities() {
        let fist = Weapon {
            profile: None,
            level: 0,
            attack_skill: 0,
            bash_skill: 0,
            cut_skill: 0,
            stab_skill: 0,
            to_hit: 0,
            bash: 0,
            edge: DamageType::Cut,
            cutting: 0,
            piercing: 0,
            unarmed: true,
            empty: true,
            natural: NaturalDamage::default(),
            condition_multiplier: 1.,
            relic: Default::default(),
            flaming: false,
        };
        for (dexterity, perception, glancing, clean) in [
            (8, 8, 0.06125, 0.215625),
            (20, 20, 0.10625, 0.328125),
            (25, 25, 0.125, 0.375),
            (45, 35, 0.125, 0.375),
            (100, 100, 0.125, 0.375),
        ] {
            let survivor = Survivor {
                strength: 8,
                dexterity,
                melee: 0,
                stamina: 0,
            };
            for (hit, expected) in [(false, glancing), (true, clean)] {
                let chance = critical_chance(survivor, perception, fist, hit);
                assert!(
                    (chance - expected).abs() < 1e-12,
                    "{dexterity}/{perception} {hit}: {chance}"
                );
            }
        }
    }

    /// Checks: a relic that doubles the cut penetration does not double the 5
    /// points of a critical cut. Why: roll_cut_damage adds them after the
    /// weapon's values. How: a blade without penetration of its own hits
    /// armor critically, with and without the relic.
    #[test]
    fn a_relic_factor_leaves_the_critical_penetration() {
        let blade = |relic| Weapon {
            profile: None,
            level: 0,
            attack_skill: 0,
            bash_skill: 0,
            cut_skill: 0,
            stab_skill: 0,
            to_hit: 0,
            bash: 0,
            edge: DamageType::Cut,
            cutting: 40,
            piercing: 0,
            unarmed: false,
            empty: false,
            natural: NaturalDamage::default(),
            condition_multiplier: 1.,
            relic,
            flaming: false,
        };
        let survivor = Survivor {
            strength: 8,
            dexterity: 8,
            melee: 0,
            stamina: 0,
        };
        let records = serde_json::json!([{"type":"MONSTER","id":"plate","hp":50,
            "speed":100,"melee_dice":1,"melee_dice_sides":1,"melee_skill":1,
            "aggression":0,"morale":0,"vision_day":1,"vision_night":1,"armor_cut":20}]);
        let data = crate::Catalog::from_json(&records.to_string()).unwrap();
        let armored = &data.monster_definition("plate").expect("monster").combat;
        let cut = |relic| {
            let buffs = Default::default();
            blade(relic).roll(survivor, true, None, Some(armored), None, &buffs)
        };
        let doubled = MeleeRelic::multiplying_penetration(DamageType::Cut, 1.);
        assert_eq!(cut(doubled), cut(MeleeRelic::default()));
    }

    /// What: verifies `SM_SKATE_BALANCE` divides survivor dodge by 5 (or 2 with
    /// `PROF_SKATER`) on `ROLLER_*` footwear, triggers `LostBalance` + 2 s
    /// `Downed` on melee hit (ignoring throw immunity and `projectile = true`),
    /// flings on `SEAT_REQUIRES_BALANCE`, and leaves `0.229.0` untouched.
    /// Why: matches BN `src/melee.cpp:2051-2055` and `src/character.cpp:10171-10198`.
    /// How: builds worlds with real `data/json` skates and a `SEAT_REQUIRES_BALANCE`
    /// vehicle part on `0.229.0` and `Wave::CURRENT`.
    #[test]
    fn skates_reduce_dodge_and_knock_down_on_hit_in_wave_17() {
        use crate::{Action, Calendar, Direction, MapSpec, Point, Wave, WorldNews};
        let data = crate::catalog::checkout::data();
        let make = |wave: Wave, item: &str, traits: &[&str]| {
            let spec: MapSpec = serde_json::from_value(serde_json::json!({
                "rows": vec!["....."; 5],
                "fill_ter": "t_floor",
            }))
            .unwrap();
            let mut w = World::new(spec.build(data).unwrap(), Point { x: 2, y: 2 }).unwrap();
            w.enable_wave(wave).unwrap();
            let mut s = Survivor::new(data);
            s.strength = 4;
            s.dexterity = 12;
            s.stamina = w.stamina_max();
            w.set_survivor(s).unwrap();
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w.enable_mobility(0).unwrap();
            w.enable_monster_tactics().unwrap();
            w.enable_advanced_tactics().unwrap();
            w.enable_combat_effects().unwrap();
            let mut profile = crate::character::CharacterProfile::valley(s, 15);
            for &tr in traits {
                profile.traits.insert(tr.into());
            }
            w.enable_training(&profile).unwrap();
            let id = w.give_starting_item(data.item_kind(item).unwrap()).unwrap();
            assert!(matches!(
                w.apply(Action::ToggleInstance(id)),
                Outcome::Worn(_)
            ));
            w
        };
        let old = Wave::of_release("0.229.0").unwrap();
        let buffs = Bonuses::default();
        for item in ["roller_blades", "rollerskates", "roller_shoes_on"] {
            let mut w_old = make(old, item, &[]);
            let mut w_new = make(Wave::CURRENT, item, &[]);
            let mut w_pro = make(Wave::CURRENT, item, &["PROF_SKATER"]);
            let base = w_old.survivor_avoidance(0, &buffs);
            let cur = w_new.survivor_avoidance(0, &buffs);
            let pro = w_pro.survivor_avoidance(0, &buffs);
            assert!(base > 1.0, "{item}: base={base}");
            assert!(
                (cur - base * 0.2).abs() < 1e-5,
                "{item}: cur={cur} base={base}"
            );
            assert!(
                (pro - base * 0.5).abs() < 1e-5,
                "{item}: pro={pro} base={base}"
            );

            // Wave 0.229.0 never knocks down on hit.
            for seed in 1..=30 {
                w_old.combat_state().rolls = Random(seed);
                w_old.check_balance_on_hit(0, false, Combatant::Monster("mon_zombie".into()));
            }
            assert!(!w_old.downed_at(0), "{item} old wave knocked down");
            assert!(w_old.take_news().is_empty());

            // Projectiles never trigger Character::on_hit balance knockdown.
            for seed in 1..=30 {
                w_new.combat_state().rolls = Random(seed);
                w_new.check_balance_on_hit(0, true, Combatant::Monster("mon_zombie".into()));
            }
            assert!(!w_new.downed_at(0), "{item} projectile knocked down");

            // Melee hits knock down for 2 seconds with LostBalance news.
            let mut fell = false;
            for seed in 1..=40 {
                let mut trial = make(Wave::CURRENT, item, &[]);
                trial.combat_state().rolls = Random(seed);
                trial.check_balance_on_hit(100, false, Combatant::Monster("mon_zombie".into()));
                if trial.downed_at(100) {
                    assert!(trial.downed_at(299));
                    assert!(!trial.downed_at(300));
                    assert!(trial
                        .take_news()
                        .contains(&WorldNews::LostBalance { who: None }));
                    fell = true;
                    break;
                }
            }
            assert!(fell, "{item} never lost balance");
        }

        // SEAT_REQUIRES_BALANCE knocks down and flings the survivor from the tile.
        let cars = crate::vehicles::VehicleCatalog::from_json(
            &serde_json::json!([
                {"type":"vehicle_part","id":"frame","item":"rock","location":"structure",
                    "symbol":"+","durability":100,
                    "flags":["BOARDABLE","SEAT_REQUIRES_BALANCE","INITIAL_PART"]},
                {"type":"vehicle","id":"board","name":"board",
                    "parts":[{"x":0,"y":0,"parts":["frame"]}]}
            ])
            .to_string(),
        )
        .unwrap();
        let spec: MapSpec = serde_json::from_value(serde_json::json!({
            "rows": vec!["....."; 5],
            "fill_ter": "t_floor",
        }))
        .unwrap();
        let mut flung = false;
        for seed in 1..=40 {
            let mut w = World::new(spec.build(data).unwrap(), Point { x: 1, y: 2 }).unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            let mut s = Survivor::new(data);
            s.strength = 4;
            w.set_survivor(s).unwrap();
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w.enable_mobility(0).unwrap();
            w.enable_monster_tactics().unwrap();
            w.enable_advanced_tactics().unwrap();
            w.enable_combat_effects().unwrap();
            w.enable_vehicles(&cars, Calendar::default()).unwrap();
            w.spawn_vehicle("board", Point { x: 2, y: 2 }, Direction::East, 0)
                .unwrap();
            assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
            assert_eq!(w.player(), Point { x: 2, y: 2 });
            w.combat_state().rolls = Random(seed);
            w.check_balance_on_hit(100, false, Combatant::Monster("mon_zombie".into()));
            if w.downed_at(100) {
                assert!(w
                    .take_news()
                    .contains(&WorldNews::LostBalance { who: None }));
                flung = w.player() != Point { x: 2, y: 2 };
                if flung {
                    break;
                }
            }
        }
        assert!(flung, "SEAT_REQUIRES_BALANCE never flung survivor");
    }
}
