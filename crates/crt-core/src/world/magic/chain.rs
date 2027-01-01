//! Child effects travel to the selected square at their own shape and
//! level. Only the outer cast pays time, costs, components and experience.
use super::{Point, Spell, SpellEffect, SpellEnergy, SpellPreview, SpellReport, World};
use crate::catalog::SpellStep;
use crate::{DamageType, DamageUnit, FieldKind, MonsterAttitude};
use anyhow::Result;
#[derive(Default)]
pub(super) struct Staged {
    pub(super) fields: Vec<(FieldKind, Vec<(Point, u8)>)>,
    pub(super) enchantments: Vec<(String, u8)>,
    pub(super) creations: Vec<(String, SpellPreview, i32)>,
}

impl World<'_> {
    pub(super) fn seeker_targets(&self, spell: &Spell, level: u8) -> Vec<Point> {
        self.zombies
            .iter()
            .filter(|m| {
                m.attitude(self.player) == MonsterAttitude::Attack
                    && self.distance_to(self.player, m.position) <= spell.range(level)
                    && self.can_see(m.position)
            })
            .map(|m| m.position)
            .collect()
    }
    pub(super) fn valid_spell_chain(&self, spell: &Spell) -> bool {
        self.available_effects(spell, 8, &mut 64)
    }
    fn available_effects(&self, spell: &Spell, depth: u8, remaining: &mut u16) -> bool {
        if !spell.supported() || depth == 0 || *remaining == 0 {
            return false;
        }
        *remaining -= 1;
        let Some(rules) = &spell.rules else {
            return true;
        };
        (rules.field_kind().is_none() || self.environment.is_some())
            && (self.injuries.is_some()
                || !(matches!(
                    spell.effect,
                    Some(SpellEffect::Heal | SpellEffect::Recover(SpellEnergy::Pain))
                ) || spell.targets.contains("self")
                    && matches!(spell.effect, Some(SpellEffect::Attack(_)))))
            && (self.needs.is_some()
                || !rules
                    .modifiers
                    .as_ref()
                    .is_some_and(|m| !m.periodic.is_empty() || !m.ticks.is_empty()))
            && (!matches!(
                spell.effect,
                Some(SpellEffect::Recover(SpellEnergy::Fatigue))
            ) || self.needs.is_some())
            && rules.followups.iter().all(|s| {
                self.spell(&s.id)
                    .is_some_and(|child| self.available_effects(child, depth - 1, remaining))
            })
    }
    pub(in crate::world) fn knows_effect_source(&self, id: &str, level: u8) -> bool {
        fn supports(w: &World, spell: &Spell, lv: u8, id: &str, level: u8, depth: u8) -> bool {
            if depth == 0 {
                return false;
            }
            if spell.id == id {
                return lv >= level;
            }
            spell.rules.as_ref().is_some_and(|r| {
                r.followups.iter().any(|effect| {
                    w.spell(&effect.id).is_some_and(|child| {
                        supports(w, child, effect.level(lv, child), id, level, depth - 1)
                    })
                })
            })
        }
        self.known_spells()
            .any(|(s, lv)| supports(self, s, lv, id, level, 8))
            || self.in_wave(crate::gates::ITEMS_CAST_SPELL)
                && self
                    .item_spell_sources()
                    .any(|(s, lv)| supports(self, s, lv, id, level, 8))
    }

    /// A scroll or its last dose can be gone by the time a saved effect
    /// is checked. Bound it by the spell and level of an actual actor.
    pub(super) fn item_spell_sources(&self) -> impl Iterator<Item = (&Spell, u8)> + '_ {
        self.map
            .catalog()
            .item_definitions()
            .flat_map(|def| def.uses.values())
            .filter_map(|action| {
                let crate::UseRule::CastSpell(spec) = &action.rule else {
                    return None;
                };
                let spell = self.spell(&spec.spell_id).filter(|s| s.supported())?;
                let level = spec.level.clamp(0, i32::from(spell.level_cap)) as u8;
                Some((spell, level))
            })
    }

    pub(super) fn spell_weapon_damage(&self, spell: &Spell) -> Vec<DamageUnit> {
        let Some(kinds) = spell
            .rules
            .as_ref()
            .map(|r| &r.melee_types)
            .filter(|v| !v.is_empty())
        else {
            return vec![];
        };
        let Some(weapon) = self.weapon() else {
            return vec![];
        };
        let Some(def) = self.item_definition(weapon) else {
            return vec![];
        };
        let wear = self
            .weapon_instance()
            .and_then(|id| self.weapon_condition(id))
            .map_or(0, |w| w.level);
        // BN spell::get_damage_instance calls item::damage_melee(type).
        // It reads the default attack and passes only its amount into the
        // spell. A held weapon's armor penetration belongs to melee hits.
        if let Some(attack) = def.default_melee_attack() {
            return kinds
                .iter()
                .copied()
                .filter_map(|kind| {
                    let amount = if kind == DamageType::Bash {
                        attack.bash(def, wear)
                    } else {
                        attack.amount(kind, wear)
                    };
                    (amount > 0).then_some(DamageUnit {
                        kind,
                        amount,
                        penetration: 0,
                    })
                })
                .collect();
        }
        [
            (DamageType::Bash, def.bashing_at_level(wear)),
            (def.edge_type(), def.cutting_at_level(wear)),
        ]
        .into_iter()
        .filter(|(kind, amount)| *amount > 0 && kinds.contains(kind))
        .map(|(kind, amount)| DamageUnit {
            kind,
            amount,
            penetration: 0,
        })
        .collect()
    }
    pub(super) fn cast_followups(
        &mut self,
        parent: &Spell,
        cast: SpellPreview,
        result: &mut SpellReport,
        staged: &mut Staged,
    ) -> Result<()> {
        let Some(rules) = &parent.rules else {
            return Ok(());
        };
        for step in &rules.followups {
            if self.hp == 0 {
                break;
            }
            self.cast_child(step, cast, result, staged)?;
        }
        Ok(())
    }

    /// The place, range and radius of an extra spell. It costs nothing.
    pub(super) fn child_area(&self, spell: &Spell, level: u8, target: Point) -> SpellPreview {
        SpellPreview {
            level,
            target,
            impact: if spell.projectile {
                self.spell_impact(target)
            } else {
                target
            },
            range: spell.range(level),
            radius: spell.radius(level),
            power: (0, 0),
            cost: 0,
            moves: 0,
            energy: SpellEnergy::None,
            progress: None,
            blood_part: None,
        }
    }

    pub(super) fn cast_child(
        &mut self,
        step: &SpellStep,
        cast: SpellPreview,
        result: &mut SpellReport,
        staged: &mut Staged,
    ) -> Result<()> {
        let spell = self.spell(&step.id).expect("validated child");
        let level = step.level(cast.level, spell);
        let target = if step.hit_self {
            self.player
        } else {
            cast.target
        };
        let mut child = self.child_area(spell, level, target);
        if self.exact_spells() && spell.flags.contains("RANDOM_TARGET") {
            let Some(target) = self.random_target(spell, child) else {
                return Ok(());
            };
            child = self.child_area(spell, level, target);
        }
        let (lo, hi) = spell.power(level);
        let scale = if matches!(spell.effect, Some(SpellEffect::Attack(_))) {
            (1. + self.spell_scale(spell, self.spell_survivor().expect("caster"))).max(0.)
        } else {
            1.
        };
        let [lo, hi] = [lo, hi].map(|n| (f64::from(n) * scale).round() as i32);
        let power = if lo == hi {
            lo
        } else {
            let state = self.magic.as_mut().expect("caster");
            (i64::from(lo)
                + state
                    .rolls
                    .below((i64::from(hi) - i64::from(lo) + 1) as u64) as i64) as i32
        };
        child.power = (lo, hi);
        self.resolve_effect(spell, child, power, result, staged)
    }
}
