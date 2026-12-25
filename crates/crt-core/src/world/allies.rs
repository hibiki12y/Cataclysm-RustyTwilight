//! Nearby allies can intercept a threat. Only companions follow the
//! survivor or use a leash. The temporary side has no owner.
use super::{gates, Monster, World, MOVES_PER_TURN};
use crate::{random::Random, Distance, FieldKind, MonsterAttitude, Point};

/// Hazards that an idle wandering pet will not walk into on its own.
const DANGEROUS_FIELDS: &[FieldKind] = &[
    FieldKind::Fire,
    FieldKind::Smoke,
    FieldKind::ToxicGas,
    FieldKind::NuclearGas,
    FieldKind::Acid,
    FieldKind::Electricity,
    FieldKind::TearGas,
    FieldKind::FlameBurst,
    FieldKind::AcidWater,
];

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
        if ally.is_docile() || ally.timers.thrall {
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
                let (slot, mon, from) = (
                    self.zombies[index].spawn_index,
                    self.zombies[index].kind.id().to_owned(),
                    self.zombies[index].position,
                );
                if !self.lua_allow_monster_move(slot, &mon, from, next, false) {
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
        if self.in_wave(gates::PET_HABITS) && !temporary {
            let ally = &self.zombies[index];
            if ally.leash_pet()
                && !ally
                    .definition
                    .is_some_and(|d| d.flags.contains("ELECTRONIC"))
                && !ally.bn_pet_effect()
                && ally.mission_pet.is_none()
                && !ally.is_docile()
                && !ally.leash_state().tied
                && !ally.recently_fed(now)
                && self.wander_pet(index, now)
            {
                return true;
            }
        }
        self.zombies[index].credit = 0;
        false
    }

    fn has_dangerous_field(&self, at: Point) -> bool {
        DANGEROUS_FIELDS
            .iter()
            .any(|&kind| self.field_at(at, kind) > 0)
    }

    fn pet_wander_safe(&self, at: Point) -> bool {
        let Some(cell) = self.map.at(at) else {
            return false;
        };
        cell.move_cost().is_some()
            && !cell.terrain.flags.contains("DEEP_WATER")
            && at != self.player
            && self.npc_at(at).is_none()
            && !self.zombies.iter().any(|m| m.hp > 0 && m.position == at)
            && self.vehicle_at(at).is_none()
            && self.traps_on(at).next().is_none()
            && !self.has_dangerous_field(at)
    }

    /// Deterministic neighbor stroll for an idle, untied, non-docile tame pet.
    fn wander_pet(&mut self, index: usize, now: u64) -> bool {
        let at = self.zombies[index].position;
        let slot = self.zombies[index].slot() as u64;
        let mut candidates = Vec::with_capacity(8);
        for dy in [-1_i32, 0, 1] {
            for dx in [-1_i32, 0, 1] {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let (Some(x), Some(y)) = (
                    i32::from(at.x)
                        .checked_add(dx)
                        .and_then(|v| u16::try_from(v).ok()),
                    i32::from(at.y)
                        .checked_add(dy)
                        .and_then(|v| u16::try_from(v).ok()),
                ) else {
                    continue;
                };
                let next = Point { x, y };
                if self.pet_wander_safe(next) {
                    candidates.push(next);
                }
            }
        }
        if candidates.is_empty() {
            return false;
        }
        let mut rng = Random(
            self.combat.0 ^ now ^ slot.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ 0x7065_745f_7761_6e64,
        );
        let next = candidates[rng.below(candidates.len() as u64) as usize];
        let Some(cost) = self.map.step_cost(at, next, self.distance) else {
            return false;
        };
        if !self.zombies[index].spend(cost.max(1)) {
            return false;
        }
        self.arrive_monster(index, next, now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Calendar, Cell, Map, Wave};

    fn yard(rows: &[&str]) -> World<'static> {
        let data = crate::catalog::checkout::data();
        let height = rows.len() as u16;
        let width = rows[0].len() as u16;
        let mut cells = Vec::with_capacity(usize::from(width * height));
        for row in rows {
            for ch in row.bytes() {
                let ter = match ch {
                    b'~' => "t_water_dp",
                    _ => "t_dirt",
                };
                cells.push(Cell {
                    terrain: data.terrain(ter).unwrap(),
                    furniture: None,
                });
            }
        }
        let mut w = World::new(
            Map::from_cells(data, width, height, cells),
            Point { x: 0, y: 0 },
        )
        .unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_settlement(Calendar::default()).unwrap();
        w.enable_lifecycle(42).unwrap();
        w
    }

    fn spawn_tame_dog(w: &mut World<'static>, at: Point) -> usize {
        w.spawn_monster(at, "mon_dog").unwrap();
        let i = w.zombies.len() - 1;
        w.zombies[i].accept_food(0);
        i
    }

    /// Checks: an idle untied tame pet wanders to a neighboring safe tile,
    /// while tied or docile pets stay put.
    /// Why: matches `pet-habits` (`A08`) acceptance criteria.
    #[test]
    fn idle_pet_wanders_unless_tied_or_docile() {
        let mut w = yard(&["...", "...", "..."]);
        let start = Point { x: 1, y: 1 };
        let i = spawn_tame_dog(&mut w, start);
        let idle_now = 61 * u64::from(MOVES_PER_TURN);
        w.zombies[i].credit = 1_000_000;
        assert!(w.advance_ally(i, idle_now));
        let after = w.zombies[i].position;
        assert_ne!(after, start);
        assert!(after.x.abs_diff(start.x) <= 1 && after.y.abs_diff(start.y) <= 1);

        // Tied pet does not wander.
        let mut tied = yard(&["...", "...", "..."]);
        let i = spawn_tame_dog(&mut tied, start);
        tied.zombies[i].timers.work_tie = true;
        tied.zombies[i].credit = 1_000_000;
        assert!(!tied.advance_ally(i, 100));
        assert_eq!(tied.zombies[i].position, start);

        // Docile/waiting pet does not wander.
        let mut docile = yard(&["...", "...", "..."]);
        let i = spawn_tame_dog(&mut docile, start);
        docile.zombies[i].timers.docile = true;
        docile.zombies[i].credit = 1_000_000;
        assert!(!docile.advance_ally(i, 100));
        assert_eq!(docile.zombies[i].position, start);

        // Older wave before PET_HABITS does not wander.
        let mut legacy = yard(&["...", "...", "..."]);
        legacy.wave = Some(Wave::of_release("0.209.0").unwrap());
        let i = spawn_tame_dog(&mut legacy, start);
        legacy.zombies[i].credit = 1_000_000;
        assert!(!legacy.advance_ally(i, idle_now));
        assert_eq!(legacy.zombies[i].position, start);
    }

    /// Checks: wandering pets never step into deep water or dangerous fields.
    /// Why: matches `pet-habits` (`A08`) danger-avoidance acceptance criteria.
    #[test]
    fn wandering_pet_avoids_deep_water_and_fire() {
        let mut w = yard(&["~~~", "~.~", "~~~"]);
        let start = Point { x: 1, y: 1 };
        let i = spawn_tame_dog(&mut w, start);
        w.zombies[i].credit = 1_000_000;
        assert!(!w.advance_ally(i, 100));
        assert_eq!(w.zombies[i].position, start);

        // Surrounded by fire fields on land.
        let mut fire = yard(&["...", "...", "..."]);
        fire.set_survivor(crate::Survivor::new(crate::catalog::checkout::data()))
            .unwrap();
        fire.enable_injuries().unwrap();
        fire.enable_combat().unwrap();
        fire.enable_environment(Calendar::default(), 8).unwrap();
        fire.enable_thermoregulation().unwrap();
        fire.enable_hazard_fields().unwrap();
        let i = spawn_tame_dog(&mut fire, start);
        for y in 0..3 {
            for x in 0..3 {
                let p = Point { x, y };
                if p != start {
                    fire.add_field(p, FieldKind::Fire, 1).unwrap();
                }
            }
        }
        fire.zombies[i].credit = 1_000_000;
        assert!(!fire.advance_ally(i, 100));
        assert_eq!(fire.zombies[i].position, start);
    }
}
