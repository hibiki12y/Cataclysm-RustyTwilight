//! Accuracy, avoidance, critical strikes and player damage against monster armor.

use super::{combined, AttackReport, Combatant, DamageReport, HitResult};
use crate::{
    random::Random, BodyPart, DamageType, Item, MonsterCombat, Outcome, Survivor, World,
    MOVES_PER_TURN,
};

fn hit_roll(rolls: &mut Random, accuracy: f32) -> f32 {
    accuracy * 5.0 + rolls.normal_offset(25.0) as f32
}

/// Character::crit_chance with the active survivor's perception.
fn critical(
    rolls: &mut Random,
    survivor: Survivor,
    perception: u8,
    to_hit: i32,
    accuracy: f32,
    dodge: i32,
) -> bool {
    let weapon = (0.5 + 0.1 * f64::from(to_hit)).clamp(0.0, 1.0);
    let stat = 0.25 + 0.01 * f64::from(survivor.dexterity) + 0.02 * f64::from(perception);
    let skill = 0.25 + 0.025 * (f64::from(survivor.melee) / 2.5).floor();
    let triple = weapon * stat * skill;
    let extra = if hit_roll(rolls, accuracy) > dodge as f32 * 1.5 {
        0.5 * (weapon * stat + stat * skill + weapon * skill - 3.0 * triple)
    } else {
        0.0
    };
    rolls.uniform() < triple + extra
}

#[derive(Clone, Copy)]
struct Weapon {
    to_hit: i32,
    bash: u16,
    edge: DamageType,
    cutting: u16,
    unarmed: bool,
    empty: bool,
}

impl Weapon {
    /// BN applies armor to the unscaled amount, then multiplies and truncates
    /// the remainder. A critical slash bypasses the first five armor points.
    fn roll(
        self,
        survivor: Survivor,
        crit: bool,
        mut rolls: Option<&mut Random>,
        target: Option<&MonsterCombat>,
        technique: Option<&crate::Technique>,
    ) -> Vec<DamageReport> {
        let mut result = Vec::with_capacity(2);
        let mut strike =
            |kind, amount: f32, multiplier: f32, armor_multiplier: f32, penetration: u32| {
                let multiplier =
                    multiplier * technique.map_or(1., |t| f32::from(t.damage_percent(kind)) / 100.);
                let raw = (amount * multiplier) as u16;
                let resistance = target.map_or(0, |stats| stats.resistance(kind));
                let armor = resistance.saturating_sub(penetration) as f32 * armor_multiplier;
                let dealt = if target.is_some_and(|stats| stats.immune(kind)) {
                    0
                } else {
                    ((amount - armor).max(0.0) * multiplier) as u16
                };
                result.push(DamageReport {
                    kind,
                    raw,
                    blocked: raw - dealt,
                    dealt,
                });
            };
        let strength = f32::from(survivor.strength);
        let mut fraction = move || rolls.as_deref_mut().map_or(0.5, |rng| rng.uniform() as f32);
        let weapon = f32::from(self.bash) + (strength / 2.0) * (1.0 + fraction());
        let mut scale = if self.unarmed { 0.8 } else { 0.7 };
        if !self.empty && weapon > 2.0 * strength {
            scale *= (1.0 + 2.0 * strength / weapon) / 2.0;
        }
        let floor = (strength / 20.0).min(1.0) * weapon;
        let amount = floor + (weapon - floor) * fraction();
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
        if self.cutting != 0 {
            let (mult, resistance, penetration) = match (self.edge, crit) {
                (DamageType::Stab, true) => (0.66, 0.66, 0),
                (DamageType::Stab, false) => (0.66, 1.0, 0),
                (_, true) => (1.0, 0.75, 5),
                (_, false) => (0.8, 1.0, 0),
            };
            strike(
                self.edge,
                f32::from(self.cutting),
                mult,
                resistance,
                penetration,
            );
        }
        result
    }
}

impl World<'_> {
    fn melee_weapon(&self, weapon: Option<Item>) -> Weapon {
        let Some(kind) = weapon else {
            return Weapon {
                to_hit: 0,
                bash: 0,
                edge: DamageType::Cut,
                cutting: self.mutation_modifiers().cut_dmg_bonus,
                unarmed: true,
                empty: true,
            };
        };
        let def = self.item_definition(kind).expect("weapon definition");
        let condition = self
            .preferred_gear_id(kind)
            .and_then(|id| self.weapon_condition(id));
        Weapon {
            to_hit: def.to_hit,
            bash: condition.map_or_else(|| def.bashing_at_level(0), |state| state.bashing),
            edge: def.edge_type(),
            cutting: def.cutting_at_level(condition.map_or(0, |state| state.level)),
            unarmed: def.flags.contains("UNARMED_WEAPON"),
            empty: false,
        }
    }

    /// BN average mode uses the midpoint at each roll. No armor, critical hit
    /// or RNG draw is involved. A damaged physical weapon keeps its own level.
    pub fn combat_damage_for(&self, weapon: Option<Item>) -> u16 {
        let Some(survivor) = self.spell_survivor() else {
            return 0;
        };
        if weapon.is_some_and(|kind| self.weapon_stats(kind).is_none()) {
            return 0;
        }
        self.melee_weapon(weapon)
            .roll(survivor, false, None, None, self.technique_for(weapon))
            .into_iter()
            .fold(0_u16, |sum, row| sum.saturating_add(row.raw))
    }

    pub(in crate::world) fn stumble_cost(&self) -> u32 {
        let Some(item) = self.weapon_instance().and_then(|id| self.instance(id)) else {
            return 0;
        };
        let strength = self.spell_survivor().expect("combat survivor").strength;
        let (weight, volume) = self.dimensions(item);
        (volume / 125 + weight / (10_000 * u64::from(strength) + 13_000)).min(60) as u32
    }

    pub(in crate::world) fn combat_strike(&mut self, index: usize) -> Outcome {
        let technique = self
            .active_technique()
            .filter(|t| !t.effects.disarm || self.zombies[index].armed());
        let extra = technique
            .and_then(|t| t.effects.area)
            .map(|area| self.area_targets(index, area))
            .unwrap_or_default();
        let outcome = self.strike_with_technique(index, technique, self.elapsed_moves);
        if matches!(outcome, Outcome::Hit | Outcome::Killed) && !extra.is_empty() {
            let critical = self
                .combat_report()
                .and_then(|log| log.attacks.last())
                .is_some_and(|r| r.result == HitResult::Critical);
            if critical || !technique.is_some_and(|t| t.effects.critical_only) {
                self.additional_strikes(&extra);
            }
        }
        outcome
    }

    pub(in crate::world) fn strike_with_technique(
        &mut self,
        index: usize,
        technique: Option<&crate::Technique>,
        now: u64,
    ) -> Outcome {
        let survivor = self.spell_survivor().expect("combat survivor");
        let weapon = self.melee_weapon(self.weapon());
        let torso = self.clothing_encumbrance(BodyPart::Torso);
        let accuracy = (f32::from(survivor.dexterity) / 4.0
            + f32::from(survivor.melee) / 2.0
            + weapon.to_hit as f32)
            * (1.0 - torso as f32 / 100.0).max(0.25);
        let mut rolls = self.combat_state().rolls;
        let target = &self.zombies[index];
        let kind = target.kind;
        let def = self.monster_definition(kind);
        let stats = def.map(|d| &d.combat);
        let penalty = stats.map_or(0, |s| i32::from(s.size_penalty));
        let stationary = def.is_some_and(|d| d.flags.contains("IMMOBILE"));
        let attack = (hit_roll(&mut rolls, accuracy) as i32)
            .saturating_sub(penalty)
            .saturating_add(if stationary { 40 } else { 0 });
        let dodge = if target.disabled_until() > now {
            0
        } else {
            stats.map_or(0, |s| 5 * i32::from(s.dodge))
        };
        let mut report = AttackReport::new(
            Combatant::Player,
            Combatant::Monster(kind.id().to_owned()),
            attack,
            dodge,
        );
        let outcome = if report.result == HitResult::Hit {
            let crit = critical(
                &mut rolls,
                survivor,
                self.perception(),
                weapon.to_hit,
                accuracy,
                dodge,
            );
            if crit {
                report.result = HitResult::Critical;
            }
            let active = technique.filter(|t| crit || !t.effects.critical_only);
            report.damage = weapon.roll(survivor, crit, Some(&mut rolls), stats, active);
            if def.is_some_and(|d| d.flags.contains("PLASTIC")) {
                let bash = &mut report.damage[0];
                bash.dealt /= 2 + rolls.below(3) as u16;
                bash.blocked = bash.raw - bash.dealt;
            }
            self.damage_monster(index, &mut report)
        } else {
            self.last_target = Some(kind);
            Outcome::Missed
        };
        if outcome == Outcome::Hit {
            if let Some(t) = technique
                .filter(|t| !t.effects.critical_only || report.result == HitResult::Critical)
            {
                if self.advanced_tactics_enabled() {
                    self.martial_effects(index, t.effects, now, &mut rolls);
                }
                self.martial_knockback(index, t.knockback);
            }
        }
        // Failed death-drop placement rolls back the attack and its random draws.
        if outcome != Outcome::Blocked {
            let state = self.combat_state();
            state.rolls = rolls;
            state.record(report);
        }
        outcome
    }

    /// Melee, projectiles and explosions use the same HP, loot and wound rules.
    pub(in crate::world) fn damage_monster(
        &mut self,
        index: usize,
        report: &mut AttackReport,
    ) -> Outcome {
        let damage = report.cap_damage(self.zombies[index].hp);
        self.damage_monster_rows(index, damage, &report.damage)
    }

    pub(in crate::world) fn damage_monster_rows(
        &mut self,
        index: usize,
        damage: u16,
        rows: &[DamageReport],
    ) -> Outcome {
        let result = self.finish_strike(index, damage);
        if result == Outcome::Hit
            && self
                .monster_definition(self.zombies[index].kind)
                .is_some_and(|def| def.combat.can_bleed)
        {
            let rules = self.map.catalog().injury_rules();
            let target = &mut self.zombies[index];
            for row in rows {
                if row.dealt > 15
                    && matches!(
                        row.kind,
                        DamageType::Cut | DamageType::Stab | DamageType::Bullet
                    )
                {
                    for _ in 0..(row.dealt / 25).clamp(1, 3) {
                        let seconds =
                            4 * (1 + self.injury_rolls.below(u64::from(row.dealt)) as u32);
                        rules.add_bleed(&mut target.bleeding, &mut target.bleed_seconds, seconds);
                    }
                }
            }
        }
        result
    }

    /// Monsters lose three HP per successful bleed check. Process the current
    /// index again after a death, since removing it shifts the next actor left.
    pub(in crate::world) fn advance_monster_bleeding(&mut self, turn: u64) {
        let rules = self.map.catalog().injury_rules();
        let mut index = 0;
        while index < self.zombies.len() {
            let actor = &mut self.zombies[index];
            if actor.bleeding > 0 {
                let lose_hp = self
                    .injury_rolls
                    .below((9 / u64::from(actor.bleeding)).max(1))
                    == 0;
                rules.decay_bleed(&mut actor.bleeding, &mut actor.bleed_seconds, turn);
                if lose_hp {
                    if actor.hp > 3 {
                        actor.hp -= 3;
                    } else if self.kill_monster(index) {
                        continue;
                    }
                }
            }
            index += 1;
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
        let projectile = special == Some(crate::SpecialAttack::Acid);
        let def = self.monster_definition(kind);
        let accuracy = def.map_or(0.0, |d| f32::from(d.combat.melee_skill));
        let survivor = self.spell_survivor().expect("combat survivor");
        let agility = (f32::from(survivor.dexterity) / 4.0
            + f32::from(self.skill("dodge"))
            + self.mutation_effects().dodge_modifier)
            .max(0.)
            * (survivor.stamina_ratio(self.stamina_max()) * 2.0).min(1.0);
        let state = self.combat_state();
        let turn = now / u64::from(MOVES_PER_TURN);
        if state.dodge_turn != turn {
            state.dodge_turn = turn;
            state.dodges = 0;
        }
        let attack = hit_roll(&mut state.rolls, accuracy) as i32;
        let dodge = ((agility - 2.0 * state.dodges as f32).max(0.0) * 5.0) as i32;
        let mut report = AttackReport::incoming(kind, attack, dodge);
        if projectile {
            report.source = super::AttackSource::Projectile;
        }
        if attack <= dodge {
            state.dodges = state.dodges.saturating_add(1);
        }
        // BN rolls monster damage even when the attack misses.
        let bash = self.roll_melee_dice(stats);
        if report.result != HitResult::Hit {
            let dodged = report.result == HitResult::Dodge;
            self.combat_state().record(report);
            if dodged && !projectile {
                self.counterattack(index, now, true);
            }
            return false;
        }
        let part = self.roll_hit_part();
        let units = match special {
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
            _ if disarmed => combined(def.map_or(&[], |d| d.combat.melee_damage.as_slice()), bash)
                .into_iter()
                .filter(|u| u.kind == DamageType::Bash)
                .collect(),
            _ => combined(def.map_or(&[], |d| d.combat.melee_damage.as_slice()), bash),
        };
        let guard = if projectile {
            0
        } else {
            self.martial_guard(now, &units)
        };
        let before = self.damage_taken;
        self.resolve_incoming(
            report,
            part,
            units,
            def.is_some_and(|d| d.flags.contains("BLEED")),
            100,
            guard,
        );
        if special == Some(crate::SpecialAttack::Bite) && self.damage_taken > before {
            self.infect_bite(part);
        }
        if guard > 0 && self.last_hit_blocked() > 0 {
            self.counterattack(index, now, false);
        }
        true
    }
}
