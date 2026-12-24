//! Choose one action from the current line of sight, then charge it
//! once. Every bullet resolves against the world left by the last one.
use crate::{
    catalog::{Firearm, Round},
    Monster, MonsterAttitude, Point, World,
};

/// Spawn slots outlive changes in vector indices. The survivor has no
/// slot, and may share a square with the animal they ride.
#[derive(Clone, Copy)]
struct Target {
    slot: Option<usize>,
    position: Point,
    shots: u16,
}

enum Action<'a> {
    Aim,
    Fire { target: Target, round: &'a Round },
}

struct Plan<'a> {
    gun: &'a Firearm,
    action: Action<'a>,
}

impl<'a> World<'a> {
    pub(in crate::world) fn protected_square(&self, p: Point) -> bool {
        p == self.player
            || self
                .zombies
                .iter()
                .any(|m| m.position == p && m.attitude(self.player) != MonsterAttitude::Attack)
    }

    fn gun_target(&self, index: usize, gun: &Firearm, range: u16, now: u64) -> Option<Target> {
        use MonsterAttitude::{Attack, Friend};
        let actor = &self.zombies[index];
        let origin = actor.position;
        let attitude = actor.attitude(self.player);
        let candidate = |m: Option<&Monster<'_>>| {
            let position = m.map_or(self.player, |m| m.position);
            let distance = self.distance_to(origin, position);
            if distance == 0 || distance > range {
                return None;
            }
            let target = Target {
                slot: m.map(|m| m.spawn_index),
                position,
                shots: gun.shots_at(distance)?,
            };
            Some((distance, target))
        };
        // A hostile gunner does not look for people on the way. From the
        // cover rules on a shooter asks for sight and range, as BN does:
        // what stands in the way takes its share of the shot.
        let reckless = attitude != Friend && self.in_wave(crate::gates::COMBAT_LINE_OF_FIRE);
        let cover = self.in_wave(crate::gates::COMBAT_COVER_DAMAGE);
        let clear = |t: &Target| {
            origin.line_to(t.position).all(|p| {
                (cover || self.map.standing_cost(p).is_some() && !self.vehicle_obstacle(p))
                    && (reckless || self.npc_at(p).is_none())
                    && (attitude != Friend || !self.protected_square(p))
            })
        };
        // Another monster that is nearer takes the gun off the survivor.
        // Residents are handled by combat-gun-targets.
        if let Some(quarry) = self.quarry(index, now) {
            if let Some(slot) = quarry.hunted() {
                let prey = self.monster_index(slot);
                let target = candidate(Some(&self.zombies[prey?]))?.1;
                return clear(&target).then_some(target);
            }
            if !quarry.is_resident() {
                return None;
            }
        }
        if attitude == Friend {
            // Rule out distant enemies before lighting or tracing a line.
            // Stop at the nearest safe target, using spawn order to break ties.
            let mut targets: Vec<_> = self
                .zombies
                .iter()
                .filter(|m| m.attitude(self.player) == Attack)
                .filter_map(|m| candidate(Some(m)))
                .collect();
            targets.sort_unstable_by_key(|(distance, t)| (*distance, t.slot));
            return targets
                .into_iter()
                .map(|(_, t)| t)
                .find(|t| self.sees_actor_at(actor, t.position, 100, now) && clear(t));
        }
        let target = if attitude == Attack && self.sees_survivor(actor, now) {
            candidate(None)?.1
        } else if self.targets_mount(index, now) {
            candidate(Some(self.ridden_animal()?))?.1
        } else {
            return None;
        };
        clear(&target).then_some(target)
    }

    pub(super) fn gun_threat(&self, index: usize, now: u64) -> bool {
        let actor = &self.zombies[index];
        let ammo = actor.ammunition();
        self.firearms(actor).iter().any(|gun| {
            let clock = actor.gun_clock(&gun.id);
            gun.aim.player
                && !clock.disabled
                && clock.aimed_until > now
                && gun.loaded(&ammo).is_some_and(|(round, _)| {
                    self.gun_target(index, gun, round.shot.range, now)
                        .is_some_and(|t| t.slot.is_none())
                })
        })
    }

    /// A preview never spends ammunition, creates a clock or rolls for a hit.
    fn gun_plan(&self, index: usize, now: u64) -> Option<Plan<'a>> {
        let actor = &self.zombies[index];
        let guns = self.firearms(actor);
        if guns.is_empty() || actor.credit == 0 || actor.is_docile() || actor.timers.disarmed {
            return None;
        }
        let ammo = actor.ammunition();
        guns.iter().find_map(|gun| {
            let clock = actor.gun_clock(&gun.id);
            if clock.disabled || clock.ready_at > now {
                return None;
            }
            let (round, available) = gun.loaded(&ammo)?;
            let mut target = self.gun_target(index, gun, round.shot.range, now)?;
            let requires_aim = if target.slot.is_some() {
                gun.aim.monster
            } else {
                gun.aim.player
            };
            let action = if requires_aim && clock.aimed_until <= now {
                Action::Aim
            } else {
                target.shots = u32::from(target.shots).min(available) as u16;
                Action::Fire { target, round }
            };
            Some(Plan { gun, action })
        })
    }

    pub(in crate::world) fn try_firearm(&mut self, index: usize, now: u64) -> bool {
        let Some(Plan { gun, action }) = self.gun_plan(index, now) else {
            return false;
        };
        let actor = &mut self.zombies[index];
        let (origin, kind) = (actor.position, actor.kind);
        actor.timers.guns.entry(gun.id.clone()).or_default().start(
            gun,
            now,
            matches!(action, Action::Aim),
        );
        let volume = match action {
            Action::Aim => {
                actor.charge_moves(u32::from(gun.aim.cost));
                gun.aim.volume
            }
            Action::Fire { target, round } => {
                actor.charge_moves(u32::from(gun.fire_cost));
                self.fire_burst(index, gun, round, target, now);
                round.volume
            }
        };
        if volume > 0 {
            self.monster_noise(kind, origin, volume, now);
        }
        true
    }

    fn fire_burst(&mut self, index: usize, gun: &Firearm, round: &Round, target: Target, now: u64) {
        let actor = &self.zombies[index];
        let origin = actor.position;
        let slot = actor.spawn_index;
        let mut ammo = actor.ammunition().into_owned();
        for ordinal in 0..target.shots {
            let Ok(shooter) = self.zombies.binary_search_by_key(&slot, |m| m.spawn_index) else {
                return;
            };
            if self.hp == 0 || self.zombies[shooter].position != origin {
                break;
            }
            let defender = if let Some(id) = target.slot {
                let Ok(i) = self.zombies.binary_search_by_key(&id, |m| m.spawn_index) else {
                    break;
                };
                if self.zombies[i].position != target.position {
                    break;
                }
                Some(i)
            } else {
                if self.player != target.position {
                    break;
                }
                None
            };
            if gun.ammo_per_shot > 0 {
                let count = ammo.get_mut(&round.id).expect("loaded cartridge");
                *count -= u32::from(gun.ammo_per_shot);
                if *count == 0 {
                    ammo.remove(&round.id);
                }
            }
            self.fire_gun_payload(shooter, defender, gun, round, ordinal, now);
        }
        if let Ok(i) = self.zombies.binary_search_by_key(&slot, |m| m.spawn_index) {
            self.zombies[i].set_ammunition(ammo);
        }
    }
}
