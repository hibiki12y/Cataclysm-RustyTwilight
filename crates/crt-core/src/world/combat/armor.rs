//! Outer-to-inner damage mitigation, per-copy armor wear and contact defenses.

use super::{
    ArmorDamage, AttackReport, AttackSource, CombatReport, Combatant, DamageReport, Impact,
};
/// What a blow brought through the defenses, before the hit points capped it.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(in crate::world) struct Struck {
    pub(super) total: u32,
    /// The part that cut or stabbed.
    pub(super) sharp: u32,
}

impl Struck {
    fn of(rows: &[DamageReport]) -> Self {
        let sum = |sharp: bool| {
            rows.iter()
                .filter(|r| !sharp || matches!(r.kind, DamageType::Cut | DamageType::Stab))
                .map(|r| u32::from(r.dealt))
                .sum()
        };
        Self {
            total: sum(false),
            sharp: sum(true),
        }
    }
}

/// The armor share of one unit of a contact and its factor after armor.
#[derive(Clone, Copy, Debug)]
pub(super) struct ContactShare {
    pub(super) armor_percent: u16,
    pub(super) factor: f64,
}

use crate::world::community::Swing;
use crate::{
    random::Random, ArmorProfile, BodyPart, BodySite, DamageType, DamageUnit, Side, World,
};

/// Character::armor_absorb with NEW_ARMOR_CALCULATION enabled. The chance to
/// chip a garment uses incoming damage, even when all of it was absorbed.
pub(in crate::world) fn wear(
    rolls: &mut Random,
    armor: ArmorProfile,
    unit: DamageUnit,
    reinforced: bool,
) -> u32 {
    if armor.unbreakable
        || armor.garment_resistance(unit.kind, reinforced) > 1000
        || rolls.below(u64::from(armor.covered_parts.max(1))) != 0
    {
        return 0;
    }
    let raw = u64::from(unit.amount);
    let chip = u64::from(armor.chip_resistance);
    let resisted = if raw >= chip {
        rolls.below(raw) < chip
    } else {
        rolls.below(100) != 0
    };
    if resisted || rolls.below(if armor.sturdy { 3 } else { 2 }) != 0 {
        return 0;
    }
    if armor.fragile {
        2 + rolls.below(2) as u32
    } else {
        1
    }
}

/// What the worn layers did with one unit.
pub(in crate::world) struct Absorbed {
    /// How much the relics raised the damage, which the caller adds to the
    /// incoming damage before it counts what was blocked.
    pub added: u16,
    /// The damage left without rounding, as BN keeps it.
    pub left: f32,
    /// The turns of fuel that the outermost garment gave off to a hot blow.
    pub fuel: u32,
}

/// One garment takes its resistance, less the penetration, off a damage unit.
fn absorb(unit: &mut DamageUnit, resistance: u32, armor_percent: u16) {
    let spent = resistance.min(u32::from(unit.penetration));
    unit.mitigate(spent + ((resistance - spent) * u32::from(armor_percent)).div_ceil(100));
}

impl World<'_> {
    /// The garments of a resident over this part, in the order in which they
    /// are worn, inner first: id, coverage of the part and profile.
    pub(in crate::world) fn garments_over(
        &self,
        id: u32,
        part: BodyPart,
    ) -> Vec<(u64, u8, ArmorProfile)> {
        let split = self.residents_defend();
        let Some(npc) = self.npc(id) else {
            return Vec::new();
        };
        let chosen = npc.chosen_armor_order();
        let mut layers: Vec<_> = chosen
            .unwrap_or_else(|| npc.worn_ids())
            .iter()
            .filter_map(|&worn| {
                let item = self.cargo_item(worn)?.kind;
                let armor = self.armor_stats(item)?;
                armor.covers_on(part, None).then_some(())?;
                let coverage = if split {
                    armor.coverage_on(part)
                } else {
                    armor.coverage
                };
                Some((worn, coverage, self.armor_profile(item)?))
            })
            .collect();
        if chosen.is_none() {
            layers.sort_by_key(|(_, _, profile)| profile.layer);
        }
        layers
    }

    /// One garment of a resident against one swing of a melee attack. BN
    /// `Character::armor_absorb` draws the coverage first, also when nothing
    /// is left, and a garment that stops all of a blow can still chip.
    pub(in crate::world) fn garment_guard(
        &mut self,
        id: u32,
        worn: u64,
        coverage: u8,
        profile: ArmorProfile,
        swing: &mut Swing,
    ) {
        // A garment that fell apart earlier in this blow is gone.
        let Some(damage) = self.cargo_damage(worn) else {
            return;
        };
        if self.combat_state().armor.below(100) >= u64::from(coverage) || swing.amount <= 0.0 {
            return;
        }
        let incoming = DamageUnit {
            kind: swing.kind,
            amount: (swing.amount * swing.multiplier.min(1.0)) as u16,
            penetration: 0,
        };
        let base = profile.resistance(swing.kind, damage);
        swing.stop(u32::from(self.modded_resistance(worn, swing.kind, base)));
        self.wear_resident(id, worn, profile, incoming);
    }

    /// Damage rows of a projectile after the garments of a resident over this
    /// part, outermost first. Their garments take wear where residents defend.
    pub(in crate::world) fn resident_armor(
        &mut self,
        id: u32,
        part: BodyPart,
        impact: &Impact<'_>,
    ) -> Vec<DamageReport> {
        let defends = self.residents_defend();
        let layers = self.garments_over(id, part);
        let mut rows = Vec::with_capacity(impact.units.len());
        for &source in impact.units {
            let mut unit = source;
            let percent = impact.shot.map_or(100, |s| s.armor_percent(unit.kind));
            for &(worn, coverage, profile) in layers.iter().rev() {
                if unit.amount == 0 && !defends {
                    break;
                }
                let Some(damage) = self.cargo_damage(worn) else {
                    continue;
                };
                if self.combat_state().armor.below(100) >= u64::from(coverage) || unit.amount == 0 {
                    continue;
                }
                let incoming = unit;
                let base = profile.resistance(unit.kind, damage);
                let resistance = u32::from(self.modded_resistance(worn, unit.kind, base));
                absorb(&mut unit, resistance, percent);
                if defends {
                    self.wear_resident(id, worn, profile, incoming);
                }
            }
            rows.push(DamageReport::mitigated(
                unit.kind,
                source.amount,
                unit.amount,
                impact.scale,
            ));
        }
        rows
    }

    /// Apply the same creature defenses to a survivor's shot, a turret
    /// burst, or a melee hit on a mount. Subtract each resistance once.
    pub(in crate::world) fn monster_hit_units(
        &self,
        index: usize,
        report: &mut AttackReport,
        impact: Impact<'_>,
    ) {
        let defenses = self.monster_defenses(&self.zombies[index]);
        for &unit in impact.units {
            let mut applied = unit;
            if let Some(stats) = &defenses {
                if let Some(shot) = impact.shot {
                    // Grazing hits have fewer points to spend on the same
                    // armor. Full hits retain the cartridge's exact curve.
                    let full = shot.damage_after_armor(unit.kind, 0);
                    let through = shot.damage_after_armor(unit.kind, stats.resistance(unit.kind));
                    applied.amount = if stats.immune(unit.kind) {
                        0
                    } else {
                        unit.amount.saturating_sub(full.saturating_sub(through))
                    };
                } else {
                    stats.mitigate(&mut applied);
                }
            }
            report.damage.push(DamageReport::mitigated(
                unit.kind,
                unit.amount,
                applied.amount,
                impact.scale,
            ));
        }
    }

    /// Acid on a bare hand uses the corresponding arm HP pool, but coverage
    /// comes from gloves and shields. Ordinary attacks hit the selected part.
    pub(in crate::world) fn protect(
        &mut self,
        part: BodyPart,
        unit: &mut DamageUnit,
        hand: Option<Side>,
        armor_percent: u16,
    ) -> Absorbed {
        let mut rolls = self.combat_state().armor;
        let added = self.protect_layers(unit, armor_percent, &mut rolls, |armor, shield| {
            hand.map_or_else(
                || {
                    armor
                        .covers_on(part, shield)
                        .then(|| armor.coverage_on(part))
                },
                |side| {
                    armor
                        .covers_hand(side, shield)
                        .then(|| armor.coverage_hand(side))
                },
            )
        });
        self.combat_state().armor = rolls;
        self.catch_fire(part, added.fuel);
        added
    }

    /// The contact determines which garment covers the hit. Field contacts
    /// have their own random stream, independent of subsequent melee rolls.
    pub(in crate::world) fn protect_layers(
        &mut self,
        unit: &mut DamageUnit,
        armor_percent: u16,
        rolls: &mut Random,
        covered: impl Fn(crate::ArmorStats, Option<Side>) -> Option<u8>,
    ) -> Absorbed {
        if self.spell_immune(unit.kind)
            || self.implant_immunity(unit.kind)
            || self.effect_immunity(unit.kind)
        {
            unit.amount = 0;
            return Absorbed {
                added: 0,
                left: 0.,
                fuel: 0,
            };
        }
        let mut added = self.relic_protect(unit);
        // A game with the natural body keeps the fraction of each layer. Its
        // integer twin in `unit` still pays for wear and penetration.
        let natural = self.natural_body();
        let mut left = f32::from(unit.amount);
        let mut layers: Vec<_> = self
            .worn_armor_ids()
            .filter_map(|id| {
                let item = self.instance(id)?.kind;
                let armor = self.armor_stats(item)?;
                let coverage = covered(armor, self.shield_side())?;
                Some((id, item, coverage, self.armor_profile(item)?))
            })
            .collect();
        self.sort_by_worn_order(&mut layers, |&(id, _, _, profile)| (id, profile.layer));
        // BN: heat burns the outermost garment over the part before it
        // absorbs anything. One that burns away absorbs nothing.
        let mut fuel = 0;
        if unit.kind == DamageType::Heat && unit.amount >= 1 {
            if let Some(&(id, item, ..)) = layers.last() {
                let burnt = self.burn_garment(id, item, rolls);
                fuel = burnt.fuel;
                if burnt.destroyed {
                    layers.pop();
                }
            }
        }
        for (id, item, coverage, profile) in layers.into_iter().rev() {
            let before = unit.amount;
            added = added.saturating_add(self.relic_item_armor(id, unit));
            left = (left + f32::from(unit.amount) - f32::from(before)).max(0.);
            // A later layer's relic can raise the damage from zero again.
            if (natural && left <= 0.) || (!natural && unit.amount == 0) {
                continue;
            }
            if rolls.below(100) >= u64::from(coverage) {
                continue;
            }
            let damage = self.armor_damage(id).expect("worn armor");
            let mut incoming = *unit;
            if natural {
                incoming.amount = left as u16;
            }
            let resistance = u32::from(self.modded_resistance(
                id,
                unit.kind,
                profile.resistance(unit.kind, damage),
            ));
            let spent = resistance.min(u32::from(unit.penetration));
            absorb(unit, resistance, armor_percent);
            left = (left - ((resistance - spent) * u32::from(armor_percent)) as f32 / 100.).max(0.);
            let reinforced = self.garment_reinforced(id);
            let increment = wear(rolls, profile, incoming, reinforced);
            if increment == 0 {
                continue;
            }
            self.wear_armor(id, item, profile, increment);
        }
        Absorbed { added, left, fuel }
    }

    /// Blocking with a shield and absorbing a hit both wear the same copy.
    pub(in crate::world) fn wear_armor(
        &mut self,
        id: u64,
        item: crate::Item,
        profile: ArmorProfile,
        increment: u32,
    ) {
        let damage = self.armor_damage(id).expect("worn armor");
        let damage = damage.saturating_add(self.absorb_reinforcement(id, increment));
        // An animal inside must get out before the garment can go.
        let destroyed = damage > profile.max_damage && self.release_before_breaking(id);
        let damage = if destroyed {
            damage
        } else {
            damage.min(profile.max_damage)
        };
        let item_id = self.item_definition(item).expect("worn armor").id.clone();
        if destroyed {
            self.destroy_armor(id);
        } else {
            self.set_armor_damage(id, damage);
        }
        self.combat_state()
            .report
            .get_or_insert_with(CombatReport::default)
            .armor_damage
            .push(ArmorDamage {
                id,
                item,
                item_id,
                damage,
                destroyed,
            });
    }

    pub(in crate::world) fn resolve_incoming(
        &mut self,
        report: AttackReport,
        part: BodyPart,
        units: Vec<DamageUnit>,
        bleed_flag: bool,
        armor_percent: Option<u16>,
        guard: crate::world::martial::Guard,
    ) -> u32 {
        self.resolve_impact(
            report,
            part,
            Impact::ordinary(&units),
            bleed_flag,
            armor_percent,
            guard,
        )
    }

    /// The result is the damage that went through the armor, also when the
    /// hit part had less hit points left.
    pub(super) fn resolve_impact(
        &mut self,
        report: AttackReport,
        part: BodyPart,
        impact: Impact<'_>,
        bleed_flag: bool,
        armor_percent: Option<u16>,
        guard: crate::world::martial::Guard,
    ) -> u32 {
        self.resolve_impact_struck(report, part, impact, bleed_flag, armor_percent, guard)
            .total
    }

    /// The same, with what a venom asks: how much of it cut or stabbed.
    pub(super) fn resolve_impact_struck(
        &mut self,
        report: AttackReport,
        part: BodyPart,
        impact: Impact<'_>,
        bleed_flag: bool,
        armor_percent: Option<u16>,
        guard: crate::world::martial::Guard,
    ) -> Struck {
        self.resolve_units(report, part, impact, bleed_flag, armor_percent, guard, &[])
    }

    /// A contact attack of a monster. Each unit has its own armor share and a
    /// factor that acts after the armor, and BN cuts the result to whole points.
    pub(super) fn resolve_contact(
        &mut self,
        report: AttackReport,
        part: BodyPart,
        units: &[DamageUnit],
        shares: &[ContactShare],
    ) -> Struck {
        let impact = Impact::ordinary(units);
        self.resolve_units(
            report,
            part,
            impact,
            false,
            None,
            Default::default(),
            shares,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn resolve_units(
        &mut self,
        mut report: AttackReport,
        part: BodyPart,
        impact: Impact<'_>,
        bleed_flag: bool,
        armor_percent: Option<u16>,
        mut guard: crate::world::martial::Guard,
        shares: &[ContactShare],
    ) -> Struck {
        report.part = Some(part);
        let mut blocked = 0_u16;
        let buffs = self.current_bonuses();
        for (nth, mut unit) in impact.units.iter().copied().enumerate() {
            let mut raw = unit.amount;
            let share = shares.get(nth);
            let hand = if report.retaliation && unit.kind == DamageType::Acid {
                Some(if part == BodyPart::ArmL {
                    Side::Left
                } else {
                    Side::Right
                })
            } else {
                None
            };
            let percent = share.map(|s| s.armor_percent).or(armor_percent);
            let percent = percent.unwrap_or_else(|| {
                if let Some(shot) = impact.shot {
                    return shot.armor_percent(unit.kind);
                }
                match (&report.attacker, report.source, report.retaliation) {
                    (Combatant::Monster(id), AttackSource::Melee, false) => self
                        .map
                        .catalog()
                        .monster_definition(id)
                        .and_then(|d| d.combat.melee_armor_percent.get(&unit.kind))
                        .copied()
                        .unwrap_or(100),
                    _ => 100,
                }
            });
            guard.apply(&mut unit, percent);
            let worn = self.protect(part, &mut unit, hand, percent);
            raw = raw.saturating_add(worn.added);
            let mut damage = if self.natural_body() {
                // Acid on a hand meets the hand, not the arm with its health.
                let site = match hand {
                    Some(Side::Left) => BodySite::HandL,
                    Some(Side::Right) => BodySite::HandR,
                    None => part.into(),
                };
                let left = self.passive_protect(site, part, &unit, worn.left, percent);
                let raw = f64::from(raw) * self.bone_factor(unit.kind);
                DamageReport::absorbed(unit.kind, raw, left, impact.scale)
            } else {
                self.implant_protect(part, &mut unit, percent);
                self.shell_protect(part, &mut unit, percent);
                unit.mitigate(u32::from(self.mutation_armor(unit.kind)) * u32::from(percent) / 100);
                unit.mitigate(buffs.damage(unit.kind).armor.max(0) as u32);
                DamageReport::mitigated(unit.kind, raw, unit.amount, impact.scale)
            };
            if let Some(share) = share {
                let cut = |amount: u16| (f64::from(amount) * share.factor) as u16;
                let (full, kept) = (cut(damage.raw), cut(damage.dealt));
                unit.amount = kept;
                damage = DamageReport::mitigated(unit.kind, full, kept, impact.scale);
            }
            let through = self.shield_absorb(unit.kind, damage.dealt);
            if through != damage.dealt {
                // The rows are scaled already.
                damage = DamageReport::mitigated(unit.kind, damage.raw, through, 1.0);
            }
            blocked = blocked.saturating_add(damage.blocked);
            report.damage.push(damage);
        }
        report.block = guard.report();
        self.last_hit = Some((part, blocked));
        self.blocked_damage = self.blocked_damage.saturating_add(blocked);
        let before = self.injuries().expect("combat survivor").part(part).hp;
        self.note_slime_hit(report.damage.iter().map(|row| row.dealt).sum());
        self.receive_units(
            part,
            report.damage.iter().map(|row| (row.kind, row.dealt)),
            bleed_flag,
        );
        let struck = Struck::of(&report.damage);
        let heat = report
            .damage
            .iter()
            .filter(|row| row.kind == DamageType::Heat)
            .map(|row| row.dealt)
            .fold(0, u16::saturating_add);
        self.heat_landed(part, heat, None);
        let cap = if self.debug_god_mode() { 0 } else { before };
        report.cap_damage(cap);
        self.combat_state().record(report);
        struck
    }

    /// What the blow recorded after `before` entries did, if there is one.
    pub(super) fn struck_since(&mut self, before: usize) -> Struck {
        let attacks = self.combat_state().report.as_ref();
        attacks
            .and_then(|log| log.attacks.get(before))
            .map_or_else(Struck::default, |row| Struck::of(&row.damage))
    }

    fn insulated(&self) -> bool {
        if self
            .weapon()
            .and_then(|item| self.item_definition(item))
            .is_some_and(|def| !def.conductive)
        {
            return true;
        }
        self.worn_armor_ids().any(|id| {
            let item = self.instance(id).expect("worn item").kind;
            self.armor_stats(item).is_some_and(|armor| {
                [Side::Left, Side::Right].into_iter().any(|side| {
                    armor.covers_hand(side, self.shield_side()) && armor.coverage_hand(side) >= 95
                }) && self
                    .item_definition(item)
                    .is_some_and(|def| !def.conductive)
            })
        })
    }

    /// monster::on_hit tests even a killing strike. BN delivers the blow after
    /// the wear, so this meets the weapon that is then in the hand. In the
    /// released waves it ran before the wear.
    pub(in crate::world) fn contact_retaliation(&mut self, reach: bool) {
        let target = self.last_target.expect("successful strike");
        let Some(def) = self.monster_definition(target) else {
            return;
        };
        let (kind, parts) = if let Some(chance) = def.combat.zapback {
            // BN: after a reach attack, empty hands cannot be shocked either.
            if self.combat_state().rolls.below(101) > u64::from(chance)
                || self.insulated()
                || (reach
                    && self.weapon().is_none()
                    && self.in_wave(crate::world::gates::ITEMS_GUN_UPKEEP_WEAPONS))
            {
                return;
            }
            (DamageType::Electric, vec![BodyPart::ArmL, BodyPart::ArmR])
        } else if let Some(chance) = def.combat.acid_splash {
            if self.combat_state().rolls.below(101) > u64::from(chance)
                || self
                    .martial_weapon(self.weapon())
                    .and_then(|item| self.item_definition(item))
                    .is_some_and(|def| !def.flags.contains("UNARMED_WEAPON"))
            {
                return;
            }
            let arm = if self.combat_state().rolls.below(2) == 0 {
                BodyPart::ArmL
            } else {
                BodyPart::ArmR
            };
            (DamageType::Acid, vec![arm])
        } else {
            return;
        };
        let amount = (1 + self.combat_state().rolls.below(5)) as u16;
        for part in parts {
            let mut report = AttackReport::incoming(target, 0, 0);
            report.retaliation = true;
            self.resolve_incoming(
                report,
                part,
                vec![DamageUnit {
                    kind,
                    amount,
                    penetration: 0,
                }],
                false,
                Some(100),
                Default::default(),
            );
        }
    }
}

#[cfg(test)]
mod split_tests;
