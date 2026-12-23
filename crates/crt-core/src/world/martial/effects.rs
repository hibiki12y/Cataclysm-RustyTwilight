//! A technique costs one attack. Each extra target rolls its own accuracy,
//! armor, contact response and death drops in original spawn order.
use super::{Outcome, World, MOVES_PER_TURN};
use crate::{random::Random, AttackArea, Monster, MonsterAttitude, Point, TechniqueEffects};

impl Monster<'_> {
    pub fn armed(&self) -> bool {
        !self.held.is_empty() && !self.disarmed()
    }
}

fn offset(p: Point, from: Point) -> (i32, i32) {
    (
        i32::from(p.x) - i32::from(from.x),
        i32::from(p.y) - i32::from(from.y),
    )
}

/// Somebody a sweep will hit, and how far away they stood when it began.
pub(in crate::world) struct Swept {
    slot: usize,
    distance: u16,
}

impl World<'_> {
    pub(in crate::world) fn area_targets(&self, index: usize, area: AttackArea) -> Vec<Swept> {
        let mut targets = Vec::new();
        let primary = &self.zombies[index];
        let (dx, dy) = offset(primary.position, self.player);
        if dx.abs().max(dy.abs()) != 1 {
            return targets;
        }
        for other in &self.zombies {
            let p = other.position;
            if primary.spawn_index == other.spawn_index
                || other.attitude(self.player) != MonsterAttitude::Attack
                || self.npc_at(p).is_some()
                || self.vehicle_at(p).is_some()
                || !self.sees(self.player, p)
            {
                continue;
            }
            let (x, y) = offset(p, self.player);
            let adjacent = x.abs().max(y.abs()) == 1;
            let include = match area {
                AttackArea::Spin => adjacent,
                AttackArea::Wide => adjacent && (dx * y - dy * x).abs() == 1 && dx * x + dy * y > 0,
                AttackArea::Impale => {
                    x == 2 * dx
                        && y == 2 * dy
                        && self.map.standing_cost(primary.position).is_some()
                        && self.vehicle_at(primary.position).is_none()
                        && self.npc_at(primary.position).is_none()
                }
            };
            if include {
                targets.push(Swept {
                    slot: other.spawn_index,
                    distance: x.abs().max(y.abs()) as u16,
                });
            }
        }
        if area == AttackArea::Spin && targets.len() < 2 {
            targets.clear();
        }
        targets
    }

    /// The whole sweep is one motion. In BN these blows even land before the
    /// one on the primary target, so nobody escapes because a boomer that the
    /// sweep kills staggers them out of reach.
    pub(in crate::world) fn additional_strikes(&mut self, targets: &[Swept]) {
        let target = self.last_target;
        for &Swept { slot, distance } in targets {
            if self.hp == 0 {
                break;
            }
            if let Ok(index) = self.zombies.binary_search_by_key(&slot, |m| m.spawn_index) {
                let aimed = self.in_wave(1).then_some(distance);
                let outcome =
                    self.strike_with_technique(index, None, self.elapsed_moves, None, false, aimed);
                if matches!(outcome, Outcome::Hit | Outcome::Killed) {
                    self.contact_retaliation(false);
                }
            }
        }
        self.last_target = target;
    }

    pub(in crate::world) fn martial_effects(
        &mut self,
        index: usize,
        e: TechniqueEffects,
        now: u64,
        rolls: &mut Random,
    ) {
        let actor = &self.zombies[index];
        let Some(def) = self.monster_definition(actor.kind) else {
            return;
        };
        let held = actor.armed();
        let position = actor.position;
        let until = |n: u8| now.saturating_add(u64::from(n) * u64::from(MOVES_PER_TURN));
        let actor = &mut self.zombies[index];
        if e.stun > 0 && !def.flags.contains("STUN_IMMUNE") {
            actor.timers.stunned_until = actor.stunned_until().max(until(e.stun));
        }
        if e.down > 0
            && actor.down_until() <= now
            && !def.flags.contains("IMMOBILE")
            && !def.flags.contains("FLIES")
        {
            actor.timers.down_until = until(e.down);
        }
        if actor.disabled_until() > now {
            actor.timers.release_grip();
            actor.credit = 0;
        }
        if e.disarm && held {
            let skill = u64::from(self.survivor.expect("combat").melee);
            let force = skill / 2 + rolls.below(skill - skill / 2 + 1);
            if force >= u64::from(def.combat.melee_skill) {
                let drops = actor.held.clone();
                if self.drop_monster_loot(position, &drops).is_ok() {
                    self.zombies[index].timers.disarmed = true;
                }
            }
        }
    }
}
