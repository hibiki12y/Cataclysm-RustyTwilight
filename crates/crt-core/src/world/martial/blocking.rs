//! Shield selection, arm guards and unarmed defense in BN. A
//! successful interception and the shield's own arm coverage are exclusive.
use super::{Arts, Bonuses, MOVES_PER_TURN};
use crate::{
    fingerprint::Fingerprint, ArmorProfile, ArmorStats, AttackReport, AttackSource, BodyPart,
    Combatant, DamageType, DamageUnit, EquipmentBlock, HitResult, Item, MartialStyle, Side, World,
};
use anyhow::{ensure, Context, Result};

fn remaining(score: u16) -> f32 {
    // logarithmic_range(0, 40, score) in cata_utility.cpp.
    let logistic = |x: f64| 1.0 / (1.0 + (-x).exp());
    let low = logistic(-4.);
    let value = logistic(4. - f64::from(score.min(40)) / 5.);
    ((value - low) / (logistic(4.) - low)) as f32
}

#[derive(Clone, Copy)]
struct Blocker {
    id: u64,
    kind: Item,
    bonus: u8,
    shield: Option<ArmorStats>,
}

impl Blocker {
    fn chance(self, part: BodyPart, side: Option<Side>, melee: Option<u8>) -> u8 {
        let Some(stats) = self.shield else { return 0 };
        if melee.is_none() && stats.covers_on(part, side) {
            return 0;
        }
        stats.intercept_chance(self.bonus, part, melee)
    }
}

#[derive(Default)]
pub(in crate::world) struct Guard {
    flat: u16,
    limb: Option<BodyPart>,
    multiplier: Option<f32>,
    equipment: Option<Equipment>,
}

struct Equipment {
    report: EquipmentBlock,
    shield: Option<(ArmorProfile, u32)>,
    projectile: bool,
    armed: bool,
    conductive: bool,
}

impl Guard {
    pub(in crate::world) fn melee(&self) -> bool {
        self.flat > 0 || self.multiplier.is_some()
    }

    pub(in crate::world) fn target(&self, original: BodyPart) -> BodyPart {
        self.limb.unwrap_or(original)
    }

    pub(in crate::world) fn report(self) -> Option<EquipmentBlock> {
        self.equipment.map(|e| e.report)
    }

    pub(in crate::world) fn apply(&mut self, unit: &mut DamageUnit, percent: u16) {
        use DamageType::*;
        let raw = unit.amount;
        let physical = matches!(unit.kind, Bash | Cut | Stab);
        if physical {
            let spent = self.flat.min(unit.amount);
            self.flat -= spent;
            unit.amount -= spent;
        }
        if let Some(e) = &self.equipment {
            if let Some((profile, damage)) = e.shield {
                if e.projectile || physical {
                    let resist = profile.resistance(unit.kind, damage);
                    let effective = u32::from(resist.saturating_sub(unit.penetration));
                    let blocked = (effective * u32::from(percent)).div_ceil(100);
                    unit.amount = unit
                        .amount
                        .saturating_sub(blocked.min(u32::from(u16::MAX)) as u16);
                    // A projectile spends penetration. A parry does not.
                    if e.projectile {
                        unit.penetration = unit.penetration.saturating_sub(resist);
                    }
                }
            }
            if !e.projectile
                && e.armed
                && (matches!(unit.kind, Acid | Heat | Cold | Dark | Light | Psi)
                    || unit.kind == Electric && !e.conductive)
            {
                unit.amount /= 5;
            }
        }
        if physical {
            if let Some(factor) = self.multiplier {
                unit.amount = (f32::from(unit.amount) * factor) as u16;
            }
        }
        if let Some(e) = &mut self.equipment {
            e.report.prevented = e.report.prevented.saturating_add(raw - unit.amount);
        }
    }
}

impl Arts {
    pub(super) fn guard_available(&self, turn: u64, bonuses: &Bonuses) -> bool {
        bonuses.blocks >= 0
            && (self.guarded != Some(turn) || i32::from(self.extra_guards) < bonuses.blocks)
    }

    pub(super) fn spend_guard(&mut self, turn: u64) {
        self.extra_guards = if self.guarded == Some(turn) {
            self.extra_guards.saturating_add(1)
        } else {
            0
        };
        self.guarded = Some(turn);
    }
}

impl World<'_> {
    /// A profession or BN import can already have a shield strapped on
    /// before the martial arts rules are initialized.
    pub fn prepare_shields(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0 && self.arts.is_none(),
            "prepare shields before equipping a new survivor"
        );
        self.shield_gear = true;
        Ok(())
    }

    /// Keep legacy combat streams and wearable slots intact on upgrade.
    pub fn enable_equipment_blocks(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0
                && self.hp > 0
                && self.martial_selection_enabled()
                && !self.equipment_blocks_enabled(),
            "equipment blocks require a new martial selection campaign"
        );
        let data = self.map.catalog();
        let mut hash = Fingerprint::new();
        for style in data.martial_styles().filter(|s| s.force_unarmed) {
            hash.record(&style.id)?;
        }
        for name in data.item_ids() {
            let Some(def) = data.item_definition(name) else {
                continue;
            };
            if def.block_bonus(true) == 0 {
                continue;
            }
            let item = data.item_kind(name).expect("known gear");
            let gear = data
                .blocking_armor(item)
                .or_else(|| Some((data.armor_stats(item)?, data.armor_profile(item)?)));
            hash.record(&(
                name,
                &def.flags,
                def.conductive,
                def.block_bonus(true),
                gear,
                gear.map(|(_, profile)| profile.guard_chip_resistance),
            ))?;
        }
        self.shield_gear = true;
        self.arts.as_mut().expect("martial arts").blocking = Some(hash.finish());
        Ok(())
    }

    pub fn equipment_blocks_enabled(&self) -> bool {
        self.arts.as_ref().is_some_and(|a| a.blocking.is_some())
    }

    fn best_blocker(&self) -> Option<Blocker> {
        if !self.equipment_blocks_enabled() {
            return None;
        }
        let weapon = self.weapon_instance().and_then(|id| {
            let kind = self.instance(id)?.kind;
            let bonus = self.item_definition(kind)?.block_bonus(false);
            (bonus > 0).then_some(Blocker {
                id,
                kind,
                bonus,
                shield: None,
            })
        });
        // BN compares each eligible worn piece to the wielded weapon's
        // score. BN wears inner layers first, so the outermost eligible
        // layer wins. max_by_key takes the last dressed piece on a tie.
        self.worn_armor_ids()
            .filter_map(|id| {
                let kind = self.instance(id)?.kind;
                let def = self.item_definition(kind)?;
                let bonus = def.block_bonus(true);
                if !def.flags.contains("BLOCK_WHILE_WORN")
                    || weapon.is_some_and(|w| w.bonus > bonus)
                {
                    return None;
                }
                let armor = self.armor_instance_stats(id)?;
                let wounds = self.injuries()?;
                let working = [BodyPart::ArmL, BodyPart::ArmR].into_iter().any(|part| {
                    let arm = wounds.part(part);
                    armor.covers_on(part, self.shield_side())
                        && !arm.fractured
                        && arm.hp > arm.max_hp / 8
                });
                working.then_some(Blocker {
                    id,
                    kind,
                    bonus,
                    shield: Some(armor),
                })
            })
            .max_by_key(|item| self.armor_profile(item.kind).map(|profile| profile.layer))
            .or(weapon)
    }

    /// Show the actual blocking item, independent of the number of attempts
    /// remaining this turn. Merely inspecting gear must never draw a roll.
    pub fn blocking_instance(&self) -> Option<u64> {
        self.best_blocker().map(|b| b.id)
    }

    pub fn projectile_block_chance(&self, part: BodyPart) -> u8 {
        self.best_blocker()
            .map_or(0, |b| b.chance(part, self.shield_side(), None))
    }

    pub(super) fn limb_block_ready(&self, style: &MartialStyle, unarmed: u8) -> bool {
        self.trained_limbs(style, unarmed).contains(&true)
    }

    fn trained_limbs(&self, style: &MartialStyle, unarmed: u8) -> [bool; 2] {
        let wounds = self.injuries().expect("combat");
        let [arm_plating, leg_plating] = self.martial_plating();
        let ready = |n: Option<u8>, plated: bool, parts: [BodyPart; 2]| {
            (plated || n.is_some_and(|level| unarmed >= level))
                && parts
                    .into_iter()
                    .any(|p| wounds.part(p).hp > 0 && !wounds.part(p).fractured)
        };
        [
            ready(
                style.arm_block,
                arm_plating,
                [BodyPart::ArmL, BodyPart::ArmR],
            ),
            ready(
                style.leg_block,
                leg_plating,
                [BodyPart::LegL, BodyPart::LegR],
            ),
        ]
    }

    /// BN compares current HP, keeping the first candidate on a tie.
    /// Legs precede arms. Without usable leg blocks even a novice tries an arm.
    fn blocking_limb(&self, [arms, legs]: [bool; 2]) -> Option<BodyPart> {
        use BodyPart::*;
        let wounds = self.injuries()?;
        let mut best = None;
        let mut most = 0;
        for (part, usable) in [
            (LegL, legs),
            (LegR, legs),
            (ArmL, arms || !legs),
            (ArmR, arms || !legs),
        ] {
            let wound = wounds.part(part);
            if usable && !wound.fractured && wound.hp > most {
                most = wound.hp;
                best = Some(part);
            }
        }
        best
    }

    fn guard_roll(&mut self, chance: u8) -> bool {
        chance > 0 && self.shield_rolls.below(100) < u64::from(chance)
    }

    fn guard_wear(&mut self, blocker: Blocker) {
        if blocker.shield.is_none() {
            self.wear_after_strike();
            return;
        }
        let profile = self.armor_profile(blocker.kind).expect("shield profile");
        let Some(chance) = self.melee_wear_chance(blocker.kind, profile.guard_chip_resistance)
        else {
            return;
        };
        if chance == 1 || self.wear_rolls.below(u64::from(chance)) == 0 {
            self.wear_armor(blocker.id, blocker.kind, profile, 1);
        }
    }

    pub(in crate::world) fn incoming_guard(
        &mut self,
        now: u64,
        part: BodyPart,
        units: &[DamageUnit],
        bonuses: &Bonuses,
        projectile: bool,
    ) -> Guard {
        if !self.equipment_blocks_enabled() {
            return Guard {
                flat: if projectile {
                    0
                } else {
                    self.martial_guard(now, units, bonuses)
                },
                ..Guard::default()
            };
        }
        if units.iter().all(|u| u.amount == 0)
            || (!projectile && self.needs.as_ref().is_some_and(|n| n.sleeping))
        {
            return Guard::default();
        }

        let turn = now / u64::from(MOVES_PER_TURN);
        let arts = self.arts.as_ref().expect("arts");
        if !projectile && !arts.guard_available(turn, bonuses) {
            return Guard::default();
        }
        let skill = self.technique_skill(arts.unarmed);
        let player = self.spell_survivor().expect("combat survivor");
        let item = self.best_blocker();
        let mut guard = Guard::default();
        let mut armed = false;
        if !projectile {
            self.arts.as_mut().expect("arts").spend_guard(turn);
            let style = self
                .martial_style()
                .or_else(|| self.map.catalog().martial_style("style_none"));
            let forced = style.is_some_and(|s| s.force_unarmed);
            armed = !forced
                && self
                    .weapon()
                    .and_then(|w| self.item_definition(w))
                    .is_some_and(|d| !d.flags.contains("UNARMED_WEAPON"));
            let trained = style.map_or([false; 2], |s| self.trained_limbs(s, skill));
            let score = if !armed && trained.contains(&true) {
                u16::from(player.strength) + u16::from(player.melee) + u16::from(skill)
            } else if let Some(b) = item {
                u16::from(player.strength)
                    + u16::from(b.bonus)
                    + u16::from(if armed {
                        player.melee
                    } else {
                        player.melee.max(skill)
                    })
            } else if armed {
                return guard;
            } else {
                1
            };
            if forced || item.is_none() {
                let Some(limb) = self.blocking_limb(trained) else {
                    return guard;
                };
                guard.limb = Some(limb);
            }
            guard.multiplier = Some(remaining(score));
            guard.flat = bonuses.block.clamp(0, i32::from(u16::MAX)) as u16;
        }
        let Some(item) = item else { return guard };
        let target = guard.target(part);
        let chance = item.chance(
            target,
            self.shield_side(),
            (!projectile).then_some(player.melee),
        );
        let caught = self.guard_roll(chance);
        if projectile && !caught {
            return guard;
        }

        let def = self.item_definition(item.kind).expect("equipped item");
        let conductive = def.conductive;
        let name = def.id.clone();
        // A damaging parry reduces protection on this very hit. A broken
        // shield is no longer an armor layer, even on its own arm.
        let previous = self.armor_damage(item.id);
        if guard.limb.is_none() {
            self.guard_wear(item);
        }
        let intercepted = caught
            && item.shield.is_some_and(|s| {
                !self.worn_armor_ids().any(|id| id == item.id)
                    || !s.covers_on(target, self.shield_side())
            });
        // Forced unarmed styles can divert a blow onto a shield. They never
        // parry with the held weapon or wear either item for a limb block.
        if guard.limb.is_some() && !intercepted {
            return guard;
        }
        let shield = intercepted.then(|| {
            (
                self.armor_profile(item.kind).expect("shield profile"),
                self.armor_damage(item.id)
                    .or(previous)
                    .expect("shield damage"),
            )
        });
        guard.equipment = Some(Equipment {
            report: EquipmentBlock {
                id: item.id,
                item: name,
                intercepted,
                prevented: 0,
            },
            shield,
            projectile,
            armed,
            conductive,
        });
        guard
    }

    /// `ended` tells that the BN save conjured this item and that its last
    /// turn has passed.
    pub(in crate::world) fn validate_equipment_block(
        &self,
        attack: &AttackReport,
        block: &EquipmentBlock,
        last_id: u64,
        wear: Option<&crate::ArmorDamage>,
        ended: bool,
    ) -> Result<()> {
        let item = self
            .map
            .catalog()
            .item_kind(&block.item)
            .context("missing blocking item")?;
        let def = self
            .item_definition(item)
            .context("missing block definition")?;
        let shield = self.armor_stats(item).is_some() && def.flags.contains("BLOCK_WHILE_WORN");
        let weapon = self.weapon_durability(item).is_some() && def.block_bonus(false) > 0;
        if shield {
            let stats = self.armor_stats(item).context("missing blocking armor")?;
            let current = if stats.is_shield() {
                self.shield_instance()
            } else {
                self.worn_armor_ids().find(|&id| id == block.id)
            };
            let live = self.instance(block.id).is_some();
            // A completed conjuration can replace the shield after monsters
            // act. A failed repair can also destroy it after the final hit.
            let replaced =
                current.is_some_and(|id| id > block.id && self.conjuration(id).is_some());
            ensure!(
                wear.map_or(true, |w| w.item == item)
                    && if live {
                        current == Some(block.id) || replaced
                    } else {
                        wear.is_some_and(|w| w.destroyed)
                            || ended
                            || self.can_expire_shield(&block.item)
                            || (current.is_none()
                                && self.repair_outcomes()
                                && attack.spell.is_none())
                    },
                "invalid shield identity"
            );
            if block.intercepted && current == Some(block.id) {
                ensure!(
                    attack
                        .part
                        .is_some_and(|p| !stats.covers_on(p, self.shield_side())),
                    "intercepted a hit already covered by the shield"
                );
            }
            if attack.spell.is_some() {
                // Projectile guards never route through the unarmed limb path.
                ensure!(
                    self.weapon_wear() != crate::WeaponWear::Always
                        || def.flags.contains("UNBREAKABLE_MELEE")
                        || wear.is_some(),
                    "missing mandatory shield wear"
                );
                let profile = self.armor_profile(item).context("missing shield profile")?;
                let limit = attack.damage.iter().fold(0_u16, |n, d| {
                    n.saturating_add(d.blocked.min(profile.resistance(d.kind, 0)))
                });
                ensure!(block.prevented <= limit, "spell exceeds shield resistance");
            }
        }
        let total = attack
            .damage
            .iter()
            .fold(0_u16, |n, d| n.saturating_add(d.blocked));
        ensure!(
            self.equipment_blocks_enabled()
                && (1..=last_id).contains(&block.id)
                && self.instance(block.id).map_or(true, |it| it.kind == item)
                && (matches!(attack.attacker, Combatant::Monster(_)) || attack.spell.is_some())
                && attack.defender == Combatant::Player
                && !attack.retaliation
                && attack.result == HitResult::Hit
                && attack.part.is_some()
                && attack.damage.iter().any(|d| d.raw > 0)
                && block.prevented <= total
                && (shield || weapon)
                && (!block.intercepted || shield)
                && match attack.source {
                    AttackSource::Projectile => block.intercepted && def.block_bonus(false) > 0,
                    AttackSource::Trap =>
                        attack.spell.is_some() && block.intercepted && def.block_bonus(false) > 0,
                    AttackSource::Melee => true,
                    _ => false,
                },
            "invalid equipment block"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests;
