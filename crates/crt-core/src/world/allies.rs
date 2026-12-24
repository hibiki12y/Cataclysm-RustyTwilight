//! Nearby allies can intercept a threat. Only companions follow the
//! survivor or use a leash. The temporary side has no owner.
use super::{Monster, World, MOVES_PER_TURN};
use crate::{Distance, MonsterAttitude, Point};

impl Monster<'_> {
    /// A turret can shoot before this check, but cannot walk towards a
    /// target. A utility bot without a damaging attack waits in place.
    fn can_engage(&self) -> bool {
        let stats = self.melee_stats();
        !["IMMOBILE", "STATIONARY", "RIDEABLE_MECH"]
            .iter()
            .any(|f| self.has_monster_flag(f))
            && ((stats.melee_dice != 0 && stats.melee_dice_sides != 0)
                || self.definition.is_some_and(|d| {
                    d.combat.melee_damage.iter().any(|u| {
                        u.amount > 0 && (!self.disarmed() || u.kind == crate::DamageType::Bash)
                    })
                }))
    }
}

impl World<'_> {
    fn ally_threat(&self, index: usize, now: u64) -> Option<usize> {
        let ally = &self.zombies[index];
        if ally.is_docile() {
            return None;
        }
        let from = ally.position;
        let gap = |p: Point| from.x.abs_diff(p.x).max(from.y.abs_diff(p.y));
        self.zombies
            .iter()
            .enumerate()
            .filter(|(_, actor)| {
                actor.attitude(self.player) == MonsterAttitude::Attack
                    && gap(actor.position) <= 8
                    && if ally.timers.friendly_until.is_some() {
                        self.sees_actor_at(ally, actor.position, 100, now)
                    } else {
                        (gap(actor.position) <= 1 || !ally.sightless(now))
                            && self.sees(from, actor.position)
                    }
            })
            .min_by_key(|(_, actor)| gap(actor.position))
            .map(|(i, _)| i)
    }

    /// Reuse the monster's normal speed, path costs, trap handling and
    /// short destination memory. Return true if it spent an action.
    pub(super) fn advance_ally(&mut self, index: usize, now: u64) -> bool {
        let ally = &self.zombies[index];
        let temporary = ally.timers.friendly_until.is_some();
        if temporary && !ally.can_engage() {
            self.zombies[index].credit = 0;
            return false;
        }
        let at = ally.position;
        let dx = u32::from(at.x.abs_diff(self.player.x));
        let dy = u32::from(at.y.abs_diff(self.player.y));
        let outside = match self.distance {
            Distance::Circular => dx * dx + dy * dy >= 7,
            Distance::Square => dx.max(dy) > 2,
        };
        let leading = !temporary && self.pet_leashes && ally.leash_state().leading;
        let threat = self.ally_threat(index, now).filter(|&i| {
            !leading
                || self.distance_to(at, self.player) <= 5
                    && self.distance_to(self.player, self.zombies[i].position) < 2
        });
        let goal = if let Some(i) = threat {
            let enemy = self.zombies[i].position;
            if at.x.abs_diff(enemy.x).max(at.y.abs_diff(enemy.y)) <= 1 {
                let stats = ally.melee_stats();
                let attacker = crate::Combatant::Monster(ally.kind.id().to_owned());
                if !self.zombies[index].spend(u32::from(stats.attack_cost).max(1)) {
                    return false;
                }
                if temporary && self.combat_enabled() {
                    self.ally_strike(index, i, now);
                } else {
                    let damage = self.roll_melee_dice(stats);
                    let by = self.culprit(&attacker);
                    self.land_blow(i, by, |world| {
                        let credit = if temporary {
                            super::death::KillCredit::Other
                        } else {
                            super::death::KillCredit::Shared
                        };
                        world.apply_monster_hit(i, u32::from(damage), credit)
                    });
                }
                return true;
            }
            Some((enemy, now))
        } else if temporary {
            // A truce never implies a follow order or a remembered owner.
            None
        } else if leading {
            (self.distance_to(at, self.player) > 1).then_some((self.player, now))
        } else if outside && self.sees_survivor(ally, now) {
            Some((
                self.player,
                now.saturating_add(5 * u64::from(MOVES_PER_TURN)),
            ))
        } else {
            ally.last_seen.filter(|&(p, until)| {
                now <= until && p != at && (p != self.player || dx.max(dy) > 1)
            })
        };
        self.zombies[index].last_seen = goal;
        if let Some((target, _)) = goal {
            if let Some((next, cost)) = self.pursuit_step(&self.zombies[index], target) {
                let (mon, from) = (
                    self.zombies[index].kind.id().to_owned(),
                    self.zombies[index].position,
                );
                if !self.lua_allow_monster_move(&mon, from, next, false) {
                    self.zombies[index].credit = 0;
                    return false;
                }
                let cost = if leading {
                    self.led_step_cost(&self.zombies[index], next, cost)
                } else {
                    cost
                };
                if !self.zombies[index].spend(cost) {
                    return false;
                }
                self.arrive_monster(index, next, now);
                return true;
            }
        }
        self.zombies[index].last_seen = None;
        self.zombies[index].credit = 0;
        false
    }
}
