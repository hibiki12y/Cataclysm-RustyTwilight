//! The contact attacks of BN's melee_actor and bite_actor against the
//! survivor, the holds that bites need, and the uncanny dodge of monsters.

use super::{AttackReport, Combatant, Contact, HitResult};
use crate::catalog::{BuffEvent, ContactAttack};
use crate::world::gates;
use crate::{BodyPart, DamageUnit, SpecialAttack, World, MOVES_PER_TURN};

const SECOND: u64 = MOVES_PER_TURN as u64;

/// BN divides the difference of the roll and the dodge towards zero, so a tie
/// within one point both hits and spends a dodge.
fn outcome(spread: f32) -> (bool, bool) {
    (spread > -1., spread < 1.)
}

/// `dice( accuracy, 10 )`.
fn sum_of_dice(accuracy: u16, rolls: &mut crate::random::Random) -> i32 {
    (0..accuracy).map(|_| 1 + rolls.below(10) as i32).sum()
}

/// `one_in( limit - dealt )`. BN's roll of one or less is certain.
fn infects(limit: u16, dealt: u32, rolls: &mut crate::random::Random) -> bool {
    let range = u64::from(limit).saturating_sub(u64::from(dealt));
    range <= 1 || rolls.below(range) == 0
}

impl World<'_> {
    /// The contact rules of BN. Older campaigns keep the plain attacks.
    pub(in crate::world) fn contacts_enabled(&self) -> bool {
        self.in_wave(gates::COMBAT_CONTACT_ATTACKS) && self.combat_effects_enabled()
    }

    /// Whether any monster holds the survivor, or a held state of a bite
    /// lasts. BN asks for the effect `grabbed`, not for the biter's grip.
    pub(in crate::world) fn held_at(&self, now: u64) -> bool {
        self.holders(now) > 0 || self.native_modifier_active_at("grabbed", now / SECOND)
    }

    /// The monsters next to the survivor whose grip lasts at `now`.
    pub(in crate::world) fn holders(&self, now: u64) -> usize {
        self.zombies
            .iter()
            .filter(|m| {
                m.timers.holding_until() > now
                    && m.position.x.abs_diff(self.player.x) <= 1
                    && m.position.y.abs_diff(self.player.y) <= 1
            })
            .count()
    }

    /// BN renews a grip each turn while the two are next to each other. Once
    /// per second, after the damage of the second and before the actors.
    pub(in crate::world) fn keep_grips(&mut self, now: u64) {
        if !self.contacts_enabled() {
            return;
        }
        let player = self.player;
        for m in &mut self.zombies {
            if m.timers.holding_until() > now {
                let near =
                    m.position.x.abs_diff(player.x) <= 1 && m.position.y.abs_diff(player.y) <= 1;
                m.timers
                    .set_holding_until(if near { now + 2 * SECOND } else { 0 });
            }
        }
    }

    /// One use of a melee or bite actor against the survivor. The caller has
    /// paid the moves and the clock. True if it hit.
    pub(in crate::world) fn contact_strike(
        &mut self,
        index: usize,
        kind: SpecialAttack,
        attack: &ContactAttack,
        now: u64,
    ) -> bool {
        let actor = &self.zombies[index];
        let species = actor.kind;
        let slot = actor.spawn_index;
        let position = actor.position;
        let def = self.monster_definition(species);
        let plain = def.map_or(0, |d| d.combat.melee_skill);
        let trained = actor.trained_melee(plain);
        let adjacent =
            position.x.abs_diff(self.player.x) <= 1 && position.y.abs_diff(self.player.y) <= 1;
        let accuracy = attack.accuracy.unwrap_or(trained as u16);
        let buffs = self.martial_bonuses(self.weapon(), now);
        let avoidance = self.survivor_avoidance(now, &buffs) * 5.0;
        let penalty = i32::from(self.size_penalty());
        let roll = sum_of_dice(accuracy, &mut self.combat_state().rolls);
        let (hit, dodged) = outcome(roll as f32 - avoidance - penalty as f32);
        if dodged {
            let state = self.combat_state();
            state.dodges = state.dodges.saturating_add(1);
        }
        let mut report = AttackReport::new(
            Combatant::Monster(species.id().to_owned()),
            Combatant::Player,
            roll - penalty,
            avoidance as i32,
        );
        report.result = if hit {
            HitResult::Hit
        } else {
            HitResult::Dodge
        };
        report.unseen_attacker = self.attacker_unseen(position);
        let mut report = Some(report);
        let teaches = self.combat_practice_enabled();
        if !hit {
            self.combat_state().record(report.take().expect("report"));
        }
        let mut index = index;
        if dodged {
            if teaches {
                self.practice_dodge(Contact::Contest.dodged(plain, trained));
            }
            self.trigger_buffs(BuffEvent::Dodge, now, now);
            if adjacent {
                self.counterattack(index, now, true);
            }
            // A counter can remove the attacker. Its tie still lands.
            match self.zombies.binary_search_by_key(&slot, |m| m.spawn_index) {
                Ok(found) => index = found,
                Err(_) if !hit => return false,
                Err(_) => index = usize::MAX,
            }
        }
        if !hit {
            return false;
        }
        if self.uncanny_evade(now) {
            let mut report = report.take().expect("report");
            report.result = HitResult::Dodge;
            self.combat_state().record(report);
            return false;
        }
        let [low, high] = attack.scale;
        let multiplier = low + (high - low) * self.combat_state().rolls.uniform();
        let part = self.contact_part(&attack.parts);
        let shares: Vec<_> = attack
            .damage
            .iter()
            .map(|u| super::ContactShare {
                armor_percent: (u.armor * 100.).round() as u16,
                factor: u.factor * multiplier,
            })
            .collect();
        let units: Vec<DamageUnit> = attack
            .damage
            .iter()
            .map(|u| DamageUnit {
                kind: u.kind,
                amount: u.amount,
                penetration: u.penetration,
            })
            .collect();
        let hundredths: f64 = attack
            .damage
            .iter()
            .map(|u| f64::from(u.amount) * u.factor * multiplier * 100.)
            .sum();
        let struck = self.resolve_contact(report.take().expect("report"), part, &units, &shares);
        let recorded = self.last_attack_index();
        let irradiated = self.in_wave(gates::ITEMS_BUTCHERY_YIELDS)
            && def.is_some_and(|d| {
                d.flags.contains("IRRADIATED") && super::strikes::irradiates(d, Some(kind))
            });
        if irradiated {
            self.expose_to_strike(hundredths as u64, struck.total > 0);
        }
        if struck.total > 0 {
            let taken = self.afflict_contact(&attack.effects, part, now);
            self.note_effects(recorded, taken);
            if let Some(limit) = attack.no_infection {
                let held = self.hp > 0 && self.held_at(now);
                if held && infects(limit, struck.total, &mut self.combat_state().rolls) {
                    self.infect_bite(part);
                }
                self.taste_toxic_flesh(slot);
            }
        }
        // BN throws also after no damage, unless the attacker is gone.
        if attack.force > 0
            && self.hp > 0
            && self.zombies.get(index).is_some_and(|m| {
                m.spawn_index == slot && m.disabled_until() <= now && m.position == position
            })
            && adjacent
        {
            self.knock_player_back(position, attack.force);
        }
        self.trigger_buffs(BuffEvent::GetHit, now, now);
        if teaches {
            self.practice_failed_dodge(Contact::Contest.struck(trained));
        }
        self.shock_monster_attacker(slot);
        true
    }

    fn contact_part(&mut self, parts: &[(BodyPart, f64)]) -> BodyPart {
        if parts.is_empty() {
            return self.roll_hit_part();
        }
        let total: f64 = parts.iter().map(|(_, w)| w).sum();
        let mut pick = self.combat_state().rolls.uniform() * total;
        for &(part, weight) in parts {
            if pick < weight {
                return part;
            }
            pick -= weight;
        }
        parts[parts.len() - 1].0
    }

    pub(in crate::world) fn last_attack_index(&mut self) -> Option<usize> {
        let report = self.combat_state().report.as_ref()?;
        report.attacks.len().checked_sub(1)
    }

    /// Name the effects of a blow in its report.
    pub(in crate::world) fn note_effects(&mut self, attack: Option<usize>, ids: Vec<String>) {
        let report = self.combat_state().report.as_mut();
        if let Some(row) = report.zip(attack).and_then(|(r, i)| r.attacks.get_mut(i)) {
            row.effects = ids;
        }
    }

    /// The chance of BN's uncanny dodge, a tenth of the dodge. None without
    /// the flag or before these rules.
    pub(in crate::world) fn uncanny_chance(&self, index: usize, now: u64) -> Option<f64> {
        if !self.contacts_enabled() {
            return None;
        }
        let m = &self.zombies[index];
        let def = m.definition.or_else(|| self.monster_definition(m.kind))?;
        if !def.flags.contains("UNCANNY_DODGE") && !m.has_monster_flag("UNCANNY_DODGE") {
            return None;
        }
        Some(f64::from(self.monster_dodge(m, def.combat.dodge, now).max(0.)) / 10.)
    }

    /// BN's monster::uncanny_dodge: one draw for a species with the flag. A
    /// success costs moves.
    pub(in crate::world) fn uncanny_dodge(&mut self, index: usize, now: u64) -> bool {
        let Some(chance) = self.uncanny_chance(index, now) else {
            return false;
        };
        let dodged = self.combat_state().rolls.uniform() < chance;
        if dodged {
            self.pay_uncanny_dodge(index);
        }
        dodged
    }

    pub(in crate::world) fn pay_uncanny_dodge(&mut self, index: usize) {
        let m = &self.zombies[index];
        let cost = m
            .definition
            .or_else(|| self.monster_definition(m.kind))
            .map_or(100, |d| d.blows.uncanny_cost);
        self.zombies[index].charge_moves(u32::from(cost));
    }

    /// Whether a saved monster may owe moves for uncanny dodges.
    pub(in crate::world) fn owes_for_uncanny(
        &self,
        m: &super::super::Monster<'_>,
        def: Option<&crate::MonsterDefinition>,
    ) -> bool {
        self.contacts_enabled()
            && (def.is_some_and(|d| d.flags.contains("UNCANNY_DODGE"))
                || m.has_monster_flag("UNCANNY_DODGE"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::random::Random;

    /// BN hits when the truncated spread is not negative and spends a dodge
    /// when it is not positive, so a difference below one point does both.
    #[test]
    fn a_near_tie_hits_and_spends_a_dodge() {
        assert_eq!(outcome(3.), (true, false));
        assert_eq!(outcome(0.5), (true, true));
        assert_eq!(outcome(-0.75), (true, true));
        assert_eq!(outcome(-1.), (false, true));
    }

    /// A contact rolls `dice(accuracy, 10)`, so skill 4 misses dodge 2 (a
    /// roll of 10) only with a sum of 9 or less: 126 of 10,000. Count many
    /// seeded rolls and compare within four standard deviations.
    #[test]
    fn the_hit_roll_is_a_sum_of_dice() {
        let mut rolls = Random(5);
        let n = 100_000;
        let misses = (0..n).filter(|_| sum_of_dice(4, &mut rolls) <= 9).count() as f64;
        let expected = f64::from(n) * 0.0126;
        assert!((misses - expected).abs() < 4. * expected.sqrt(), "{misses}");
        assert_eq!(sum_of_dice(0, &mut rolls), 0);
    }

    /// The infection roll is `one_in(limit - damage)`; at one or less it is
    /// certain and draws nothing.
    #[test]
    fn a_small_limit_infects_without_a_draw() {
        let mut rolls = Random(9);
        let before = rolls.0;
        assert!(infects(14, 13, &mut rolls) && infects(14, 30, &mut rolls));
        assert_eq!(rolls.0, before);
        let n = 60_000;
        let hits = (0..n).filter(|_| infects(14, 4, &mut rolls)).count() as f64;
        let expected = f64::from(n) / 10.;
        assert!((hits - expected).abs() < 4. * expected.sqrt(), "{hits}");
    }

    /// A downed UNCANNY_DODGE monster has 0 dodge and never dodges. A runtime
    /// UNCANNY_DODGE flag also allows move debt in `owes_for_uncanny`.
    #[test]
    fn downed_monster_never_uncanny_dodges_and_runtime_flag_allows_debt() {
        let data = crate::catalog::checkout::data();
        let spec: crate::MapSpec = serde_json::from_value(serde_json::json!({
            "rows": ["......"], "fill_ter": "t_floor"
        }))
        .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), crate::Point { x: 0, y: 0 }).unwrap();
        w.enable_wave(crate::Wave::CURRENT).unwrap();
        w.set_survivor(crate::Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_combat_effects().unwrap();
        w.spawn_monster(crate::Point { x: 2, y: 0 }, "mon_hallu_hatman")
            .unwrap();
        assert_eq!(w.uncanny_chance(0, 0), Some(2.0));
        w.zombies[0].timers.down_until = 5 * SECOND;
        assert_eq!(w.uncanny_chance(0, 0), Some(0.0));
        assert!(!w.uncanny_dodge(0, 0));
        // A species without the flag gets debt allowance when imported with
        // the runtime monster flag.
        let native: crate::world::bn_save::monsters::NativeMonster =
            serde_json::from_value(serde_json::json!({
                "position": {"x": 3, "y": 0},
                "kind": "mon_zombie",
                "speed": null,
                "credit": 0,
                "mood": {"anger": null, "morale": null, "aggro_character": null, "player_anger": 0, "friendly": false},
                "monster_flags": ["UNCANNY_DODGE"],
                "bleeding": 0,
                "bleed_seconds": 0,
                "stunned": 0,
                "downed": 0,
                "cooldowns": {},
                "disabled": [],
                "no_extra_death_drops": false,
                "items": []
            }))
            .unwrap();
        // Plain mon_zombie without the flag may not owe uncanny debt.
        w.spawn_monster(crate::Point { x: 3, y: 0 }, "mon_zombie")
            .unwrap();
        let def = w.monster_definition(w.zombies[1].kind);
        assert!(!w.owes_for_uncanny(&w.zombies[1], def));
        w.zombies[1].native = Some(std::sync::Arc::new(native));
        let def = w.monster_definition(w.zombies[1].kind);
        assert!(w.zombies[1].has_monster_flag("UNCANNY_DODGE"));
        assert!(w.owes_for_uncanny(&w.zombies[1], def));
    }
}
