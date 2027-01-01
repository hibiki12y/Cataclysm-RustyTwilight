//! Deterministic estimates for the item window. BN uses the default
//! attack's damage and the accuracy of each displayed attack for DPS.

use super::{critical_chance, BodyPart, DamageType, Swing, World};
use crate::world::combat::effective_dps;
use crate::{ItemInstance, MonsterCombat, Side, WeaponStats};

/// What this survivor would do with this particular copy.
#[derive(Clone, Debug)]
pub struct MeleeEstimate {
    /// Damage per second against an ordinary, an agile and an armored
    /// target, in the order of the item card's attack sections.
    pub dps: Vec<[f64; 3]>,
    /// Critical chance in percent, before and after beating dodge by half.
    pub critical: [u8; 2],
    /// Average and critical damage before armor. Retain fractions until display.
    pub damage: Vec<(DamageType, [f32; 2])>,
    pub moves: u32,
}

/// Apply armor before the damage multiplier, and truncate each kind of
/// damage separately as the combat resolver does.
fn damage_against(swings: &[Swing], target: &MonsterCombat, scale: f32) -> f64 {
    swings
        .iter()
        .copied()
        .filter(|s| !target.immune(s.kind))
        .map(|mut swing| {
            swing.stop(target.resistance(swing.kind));
            swing.multiplier *= scale;
            f64::from(swing.value())
        })
        .sum()
}

impl<'a> World<'a> {
    /// BN item::combat_info, without changing equipment or consuming combat rolls.
    pub fn melee_estimate(&self, item: ItemInstance) -> Option<MeleeEstimate> {
        let survivor = self.spell_survivor()?;
        let data = self.map.catalog();
        let def = data.definition_for_item(item.kind)?;
        let default = def.melee_attacks.get("DEFAULT");
        if (default.is_some() || def.melee_attacks.is_empty())
            && def.to_hit <= 0
            && def.bashing <= 0
            && def.cutting <= 0
            && !default.is_some_and(|attack| attack.damage.iter().any(|d| d.amount > 0))
        {
            return None;
        }
        let weapon = |profile| self.melee_weapon_at(Some(item.kind), profile, Some(item.id));
        let first = weapon(def.default_melee_attack());
        let buffs = self.martial_bonuses(Some(item.kind), self.elapsed_moves);
        let swings = [false, true].map(|crit| first.swings(survivor, crit, None, None, &buffs));
        let damage = [DamageType::Bash, DamageType::Cut, DamageType::Stab]
            .into_iter()
            .filter_map(|kind| {
                let pair = [&swings[0], &swings[1]].map(|hits| {
                    hits.iter()
                        .filter(|s| s.kind == kind)
                        .map(|s| s.amount * s.multiplier)
                        .sum::<f32>()
                });
                (kind == DamageType::Bash || pair != [0.; 2]).then_some((kind, pair))
            })
            .collect();

        let torso = self.clothing_encumbrance(BodyPart::Torso);
        let hands = self.hand_encumbrance(Side::Left) + self.hand_encumbrance(Side::Right);
        let (weight, volume) = self
            .cargo_dimensions(item.id)
            .unwrap_or_else(|| self.dimensions(item));
        let stats = WeaponStats::held(def).with_dimensions(weight, volume);
        let moves = survivor.swing_cost(
            Some(stats),
            self.stamina_max(),
            torso + hands / 2,
            self.hands_restricted(),
        );
        let moves =
            ((buffs.attack_cost(moves) as f32 * self.mutation_effects().attackcost_modifier)
                as u32)
                .max(25);
        let perception = self.perception();
        let chances =
            |w| [false, true].map(|clean| critical_chance(survivor, perception, w, clean));
        let critical = chances(first).map(|p| (100. * p) as u8);
        let rapid = def.techniques.contains("RAPID");
        let targets = ["debug_mon", "debug_mon_agile", "debug_mon_armored"].map(|id| {
            data.monster_definition(id).map(|d| {
                let hits = [1., 0.66].map(|scale| {
                    (
                        damage_against(&swings[0], &d.combat, scale),
                        damage_against(&swings[1], &d.combat, scale),
                    )
                });
                (f64::from(d.combat.dodge), hits)
            })
        });
        let mut dps = Vec::new();
        if let [Some(best), Some(agile), Some(armored)] = targets {
            let against = |w: super::Weapon<'a>| {
                let skill = if self.weapon().is_none() || w.unarmed {
                    self.cqb_skill("unarmed")
                } else {
                    w.attack_skill
                };
                let accuracy = (f32::from(survivor.dexterity) / 4.
                    + f32::from(skill) / 3.
                    + f32::from(survivor.melee) / 2.
                    + w.to_hit as f32)
                    * (1. - torso as f32 / 100.).max(0.25);
                [best, agile, armored].map(|(dodge, hits)| {
                    effective_dps(f64::from(accuracy), dodge, moves, chances(w), hits, rapid)
                })
            };
            if default.is_some() || def.melee_attacks.is_empty() {
                dps.push(against(weapon(default)));
            } else {
                dps.extend(
                    def.melee_attacks
                        .values()
                        .map(|profile| against(weapon(Some(profile)))),
                );
            }
        }
        Some(MeleeEstimate {
            dps,
            critical,
            damage,
            moves,
        })
    }
}
