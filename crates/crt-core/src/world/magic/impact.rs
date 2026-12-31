//! BN damage_targets routes every positive spell impact through projectile
//! defense. Its travel shape only decides whether it reaches the survivor.
use super::{Spell, SpellEffect, World};
use crate::{AttackReport, AttackSource, BodyPart, Combatant, DamageUnit, HitResult, SpellShape};
use anyhow::{ensure, Context, Result};

impl World<'_> {
    pub(in crate::world) fn spell_hit_player(
        &mut self,
        spell: &Spell,
        source: AttackSource,
        unit: DamageUnit,
    ) {
        // A default player spell and the shipped damaging traps have zero
        // aim error. BN spreads hits over 0..0.9, with torso chances of
        // 100/80/50/20% after the head band. Each limb gets 29/360.
        let part = match self.hit_rolls.below(360) {
            0..=39 => BodyPart::Head,
            40..=243 => BodyPart::Torso,
            244..=272 => BodyPart::ArmL,
            273..=301 => BodyPart::ArmR,
            302..=330 => BodyPart::LegL,
            _ => BodyPart::LegR,
        };
        let mut units = vec![unit];
        if source == AttackSource::Projectile {
            units.extend(
                self.spell_weapon_damage(spell)
                    .into_iter()
                    .filter(|u| u.kind != unit.kind),
            );
        }
        let guard = self.incoming_guard(
            self.elapsed_moves,
            part,
            &units,
            &self.current_bonuses(),
            true,
        );
        let mut report = AttackReport::new(Combatant::Player, Combatant::Player, 0, 0);
        report.spell = Some(spell.id.clone());
        report.source = source;
        self.resolve_incoming(report, part, units, false, Some(100), guard);
    }

    pub(in crate::world) fn monster_spell_hit_player(
        &mut self,
        caster: &str,
        spell: &Spell,
        unit: DamageUnit,
    ) {
        let part = match self.hit_rolls.below(360) {
            0..=39 => BodyPart::Head,
            40..=243 => BodyPart::Torso,
            244..=272 => BodyPart::ArmL,
            273..=301 => BodyPart::ArmR,
            302..=330 => BodyPart::LegL,
            _ => BodyPart::LegR,
        };
        let units = vec![unit];
        let guard = self.incoming_guard(
            self.elapsed_moves,
            part,
            &units,
            &self.current_bonuses(),
            true,
        );
        let mut report = AttackReport::new(
            Combatant::Monster(caster.to_owned()),
            Combatant::Player,
            0,
            0,
        );
        report.spell = Some(spell.id.clone());
        report.source = AttackSource::Projectile;
        self.resolve_incoming(report, part, units, false, Some(100), guard);
    }

    /// An ethereal shield can expire while time advances after the impact.
    pub(in crate::world) fn can_expire_shield(&self, item: &str) -> bool {
        self.arcana_enabled()
            && self.map.catalog().spells().any(|s| {
                s.effect == Some(SpellEffect::Create)
                    && !s.flags.contains("PERMANENT")
                    && s.rules.as_ref().and_then(|r| r.product.as_deref()) == Some(item)
                    && self.knows_effect_source(&s.id, 0)
            })
    }

    pub(in crate::world) fn validate_spell_hit(&self, hit: &AttackReport, id: &str) -> Result<()> {
        if let Combatant::Monster(ref caster) = hit.attacker {
            let first = hit.damage.first().context("missing spell damage")?;
            let spell = self.spell(id).context("unknown spell impact")?;
            let declared = self
                .map
                .catalog()
                .monster_definition(caster)
                .and_then(|def| {
                    def.tactics.declared.values().find_map(|attack| {
                        let decl = crate::catalog::MonsterSpell::read(attack).ok()?;
                        (attack.actor.as_deref() == Some("spell") && decl.spell_id == id)
                            .then_some(decl)
                    })
                });
            let bound = declared.map(|decl| {
                let (_, max) = spell.power(decl.level);
                f64::from(max.max(0)) * self.bone_bound(hit, first.kind)
            });
            ensure!(
                self.in_wave(crate::world::gates::COMBAT_MONSTER_SPELLS)
                    && hit.source == AttackSource::Projectile
                    && hit.defender == Combatant::Player
                    && hit.result == HitResult::Hit
                    && hit.part.is_some_and(|p| p == p.main())
                    && !hit.retaliation
                    && hit.technique.is_none()
                    && hit.weapon_attack.is_none()
                    && hit.attack_roll == 0
                    && hit.dodge_roll == 0
                    && first.raw > 0
                    && hit.damage.len() == 1
                    && (spell.effect == Some(SpellEffect::Attack(first.kind))
                        || (spell.id == "fpf_boss_shockwave"
                            && first.kind == crate::DamageType::Heat))
                    && bound.is_some_and(|limit| f64::from(first.raw) <= limit),
                "invalid monster spell impact"
            );
            return Ok(());
        }
        let data = self.map.catalog();
        let spell = self.spell(id).context("unknown spell impact")?;
        let first = hit.damage.first().context("missing spell damage")?;
        let valid = match hit.source {
            AttackSource::Projectile => spell.rules.as_ref().is_some_and(|r| {
                // Buffs can expire and a weapon can break during the cast.
                // Bound pure spell damage across all levels and stat bonuses.
                let above = |limit| i32::from(self.stat_limit(limit)) - 8;
                let delta = above(20)
                    * (i32::from(spell.scale_int)
                        + i32::from(spell.scale_dex)
                        + i32::from(r.scale_per))
                    + above(40) * i32::from(spell.scale_str);
                let base = spell.power(0).1.max(spell.power(spell.level_cap).1);
                let limit = f64::from(base) * (1. + data.spell_stat_scale() * f64::from(delta));
                // An exact hit deals 90% to 110% of the amount.
                let limit = limit * if self.exact_spells() { 1.1 } else { 1. };
                let adds_melee = r.melee_edge
                    || r.melee_types.contains(&first.kind)
                    || spell.flags.contains("ADD_MELEE_DAM");
                matches!(r.shape, SpellShape::Blast | SpellShape::Projectile)
                    && (adds_melee
                        || f64::from(first.raw) <= limit.round() * self.bone_bound(hit, first.kind))
                    && spell.targets.contains("self")
                    && spell.effect == Some(SpellEffect::Attack(first.kind))
                    && self.knows_effect_source(id, 0)
                    && hit.damage[1..]
                        .iter()
                        .all(|d| d.kind != first.kind && r.melee_types.contains(&d.kind))
            }),
            AttackSource::Trap => {
                let (min, max) = spell.power(0);
                self.traps_enabled()
                    && id.starts_with("spell_trap_")
                    && spell.trap_damage() == Some(first.kind)
                    && hit.damage.len() == 1
                    && i32::from(first.raw) >= min.clamp(0, 65535)
                    && f64::from(first.raw)
                        <= f64::from(max.clamp(0, 65535)) * self.bone_bound(hit, first.kind)
                    && data.traps().any(|t| {
                        t.action == "spell"
                            && t.spell_data.as_ref().and_then(|s| s["id"].as_str()) == Some(id)
                    })
            }
            _ => false,
        };
        ensure!(
            self.equipment_blocks_enabled()
                && valid
                && hit.attacker == Combatant::Player
                && hit.defender == Combatant::Player
                && hit.result == HitResult::Hit
                && hit.part.is_some_and(|p| p == p.main())
                && !hit.retaliation
                && hit.technique.is_none()
                && hit.weapon_attack.is_none()
                && hit.attack_roll == 0
                && hit.dodge_roll == 0
                && first.raw > 0,
            "invalid spell impact"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests;
