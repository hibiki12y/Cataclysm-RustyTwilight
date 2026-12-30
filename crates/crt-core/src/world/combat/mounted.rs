//! Attacks against the animal and against the rider share a position,
//! but not a dodge roll. Only a direct attack on the mount can be diverted.
use super::{
    strikes::{creature_damage, hit_roll},
    AttackReport, AttackSource, Combatant, DamageReport, HitResult, Impact,
};
use crate::{
    DamageType, DamageUnit, MonsterAttitude, Outcome, SpecialAttack, World, MOVES_PER_TURN,
};

impl World<'_> {
    /// Hostile creatures normally aim at the survivor first. A monster
    /// ignoring humans can still be hostile to a friendly animal.
    pub(in crate::world) fn targets_mount(&self, index: usize, now: u64) -> bool {
        if !self.native_companions_enabled() || !self.is_riding() {
            return false;
        }
        let actor = &self.zombies[index];
        let Some(def) = actor.definition else {
            return false;
        };
        if actor.attitude(self.player) != MonsterAttitude::Ignore || !self.sees_survivor(actor, now)
        {
            return false;
        }
        let mood = actor.mood();
        let Some(mount) = self.ridden_animal().and_then(|m| m.definition) else {
            return false;
        };
        if self.has_mutation("THRESH_MYCUS") && def.species.contains("FUNGUS")
            || self.has_mutation("PROF_FERAL")
                && def.species.contains("ZOMBIE")
                && mount.species.contains("ZOMBIE")
        {
            return false;
        }
        let anger = if actor.has_monster_flag("FACTION_MEMORY") {
            actor.anger_towards(&mount.default_faction)
        } else {
            mood.anger.unwrap_or(def.aggression)
        };
        !mood.friendly && mood.morale.unwrap_or(def.morale) >= 0 && anger >= 10
    }

    /// BN redirects a landed melee blow *after* the mount's dodge. A
    /// projectile that reaches the square diverts *before* either dodge.
    pub(super) fn direct_mount_attack(&mut self, report: &mut AttackReport, now: u64) {
        let mount = self.ridden_animal().expect("direct mounted attack");
        let stats = &mount.definition.expect("ridden creature").combat;
        let id = mount.kind.id().to_owned();
        let projectile = report.source == AttackSource::Projectile;
        let dodge = self.dodge_roll_of(mount, Some(stats), now);
        let attack = if projectile {
            report.attack_roll
        } else {
            report
                .attack_roll
                .saturating_sub(i32::from(stats.size_penalty))
        };
        let mut direct = AttackReport::new(
            report.attacker.clone(),
            Combatant::Monster(id.clone()),
            attack,
            dodge,
        );
        direct.source = report.source;
        let chance = self.rider_hit_denominator();
        let reaches = if projectile {
            attack >= 0
        } else {
            direct.result == HitResult::Hit
        };
        if reaches && chance.is_some_and(|n| self.combat_state().rolls.below(n) == 0) {
            if !projectile {
                direct.defender = Combatant::Player;
                *report = direct;
            }
        } else {
            *report = direct;
        }
        report.aimed_mount = Some(id);
    }

    pub(super) fn resolve_mount_damage(&mut self, report: AttackReport, units: Vec<DamageUnit>) {
        let index = self.ridden_index().expect("mount hit");
        self.resolve_creature_damage(index, report, Impact::ordinary(&units));
    }

    pub(in crate::world) fn resolve_creature_damage(
        &mut self,
        index: usize,
        mut report: AttackReport,
        impact: Impact<'_>,
    ) -> super::Passed {
        self.monster_hit_units(index, &mut report, impact);
        // Read before the health cuts the rows. The deaths that follow add
        // reports of their own.
        let passed = super::Passed::of(&report.damage);
        let damage = report.impact_damage();
        report.cap_damage(self.zombies[index].hp);
        let target_pos = self.zombies[index].position;
        let mut blasts = Default::default();
        let by = self.culprit(&report.attacker);
        match self.land_blow(index, by, |world| {
            world.hit_in(
                index,
                damage,
                crate::world::death::KillCredit::Other,
                &mut blasts,
            )
        }) {
            Outcome::Hit if impact.shot.is_some() => self.bleed_from_hit(index, &report.damage),
            Outcome::Blocked => {
                // A full ground stack leaves both gear and health intact.
                report.cap_damage(0);
            }
            _ => {}
        }
        let witnessed = !self.faction_fights()
            || !crate::World::between_monsters(&report)
            || (!self.asleep() && (!report.unseen_attacker || !self.attacker_unseen(target_pos)));
        if witnessed {
            self.combat_state().record(report);
        }
        blasts.resolve(self);
        passed
    }

    pub(in crate::world) fn mech_melee_damage(&self) -> Option<u16> {
        if !self.piloting_mech() {
            return None;
        }
        let m = self.ridden_animal()?;
        let stats = m.melee_stats();
        let dice = u16::from(stats.melee_dice) * (1 + u16::from(stats.melee_dice_sides)) / 2;
        Some(
            m.definition?
                .combat
                .melee_damage
                .iter()
                .filter(|u| !m.disarmed() || u.kind == DamageType::Bash)
                .fold(dice, |n, u| n.saturating_add(u.amount)),
        )
    }

    pub(in crate::world) fn mech_strike(&mut self, index: usize) -> Outcome {
        let mech = self.ridden_animal().expect("piloted mech");
        if !self.mount_powered() || mech.cannot_act(self.elapsed_moves) {
            return Outcome::Blocked;
        }
        let def = mech.definition.expect("mech stats");
        let stats = mech.melee_stats();
        let disarmed = mech.disarmed();
        let accuracy = mech.trained_melee(def.combat.melee_skill)
            + self.condition_hit(mech, self.elapsed_moves);
        let mut rolls = self.combat_rules.as_ref().expect("combat").rolls;
        let smash = def
            .tactics
            .timing(SpecialAttack::Smash, true, true)
            .is_some()
            && !mech.special_disabled(SpecialAttack::Smash)
            && rolls.below(3) == 0;
        let target = &self.zombies[index];
        let stationary = target.has_monster_flag("IMMOBILE");
        let combat = self.monster_defenses(target);
        let penalty = combat.as_ref().map_or(0, |s| i32::from(s.size_penalty));
        let attack = (hit_roll(&mut rolls, accuracy) as i32).saturating_sub(penalty);
        let dodge = self.dodge_roll_of(target, combat.as_deref(), self.elapsed_moves);
        let mut report = AttackReport::new(
            Combatant::Monster(def.id.clone()),
            Combatant::Monster(target.kind.id().to_owned()),
            attack,
            dodge,
        );
        if smash
            && self.native_companion_actions_enabled()
            && !stationary
            && report.result == HitResult::Hit
        {
            let velocity = u32::from(stats.melee_dice) * u32::from(stats.melee_dice_sides) * 3;
            return self.hydraulic_strike(index, velocity, report, rolls);
        }
        let before = self.combat;
        let bash = if smash {
            0
        } else {
            self.roll_melee_dice(stats)
        };
        let mut blasts = Default::default();
        let result = if report.result != HitResult::Hit || smash && stationary {
            if smash && stationary {
                report.result = HitResult::Miss;
            }
            Outcome::Missed
        } else {
            if smash {
                // mattack::smash_specific flings the target at three times
                // maximum bash. Legacy campaigns stop at the first blocked square.
                let velocity = u32::from(stats.melee_dice) * u32::from(stats.melee_dice_sides) * 3;
                let scale = if self.zombies[index].has_monster_flag("FLIES") {
                    0
                } else {
                    match penalty {
                        30 => 2,
                        15 => 6,
                        -10 => 14,
                        -20 => 20,
                        _ => 10,
                    }
                };
                let force = (velocity + rolls.below(u64::from(velocity) + 1) as u32) / 9;
                let raw = (force * 6 * scale / 10).min(u32::from(u16::MAX)) as u16;
                let armor = combat
                    .as_ref()
                    .map_or(0, |s| s.resistance(DamageType::Bash) / 2);
                let blocked = u32::from(raw).min(armor) as u16;
                report.damage.push(DamageReport {
                    kind: DamageType::Bash,
                    raw,
                    blocked,
                    dealt: raw - blocked,
                    flared: crate::world::Flared::None,
                });
            } else {
                let units = creature_damage(Some(def), bash, disarmed);
                self.monster_hit_units(index, &mut report, Impact::ordinary(&units));
            }
            let by = self.culprit(&report.attacker);
            // The mech is the killer, not its pilot.
            let credit = crate::world::death::KillCredit::Shared;
            self.land_blow(index, by, |world| {
                world.damage_monster_as(index, &mut report, credit, &mut blasts)
            })
        };
        if result == Outcome::Blocked {
            self.combat = before;
            return result;
        }
        if smash && result == Outcome::Hit {
            let range = (u32::from(stats.melee_dice) * u32::from(stats.melee_dice_sides) * 3 / 10)
                .min(255) as u8;
            self.martial_knockback(index, range);
            let turns = rolls.below(match penalty {
                30 => 2,
                15 => 3,
                -10 => 6,
                -20 => 8,
                _ => 5,
            });
            if turns != 0 {
                let until = self
                    .elapsed_moves
                    .saturating_add(turns * u64::from(MOVES_PER_TURN));
                self.zombies[index].timers.down_until =
                    self.zombies[index].timers.down_until.max(until);
            }
        }
        self.spend_mech_power(if smash { 5 } else { 2 });
        self.combat_state().rolls = rolls;
        self.combat_state().record(report);
        blasts.resolve(self);
        result
    }
}
