//! Threats can communicate a fixed destination. No signal tracks a moving
//! survivor or permits movement through occupied squares.
use super::{
    allies, distance, pack, Monster, MonsterAttitude, MonsterDefinition, Point, SpecialAttack,
    World, RALLY,
};
use crate::{Direction, ZombieStats};
use std::collections::VecDeque;

impl Monster<'_> {
    pub(in crate::world) fn horde_destination(&mut self, goal: Point, now: u64, interest: u8) {
        if self.position != goal && self.definition.is_some_and(pack) {
            let turns = u64::from(distance(self.position, goal)) + u64::from(interest);
            self.timers.rally =
                Some((goal, now.saturating_add((turns * super::SECOND).min(RALLY))));
        }
    }

    pub fn rally_destination(&self, now: u64) -> Option<Point> {
        let (p, until) = self.timers.rally?;
        (now < until && self.position != p).then_some(p)
    }
    pub(in crate::world) fn clear_pursuit(&mut self) {
        self.last_seen = None;
        self.timers.rally = None;
        self.timers.release_grip();
        self.timers.state.leave_map();
        self.credit = 0;
    }
    pub(in crate::world) fn finish_rally(&mut self, now: u64) {
        if self.rally_destination(now).is_none() {
            self.timers.rally = None;
        }
    }
    pub fn disarmed(&self) -> bool {
        self.timers.disarmed
    }
    pub fn stunned_until(&self) -> u64 {
        self.timers.stunned_until
    }
    pub fn down_until(&self) -> u64 {
        self.timers.down_until
    }
    pub(in crate::world) fn disabled_until(&self) -> u64 {
        self.stunned_until().max(self.down_until())
    }
    pub(in crate::world) fn melee_stats(&self) -> ZombieStats {
        let mut stats = self.stats;
        if self.disarmed() {
            stats.melee_dice_sides /= 2;
        }
        stats
    }
}

impl World<'_> {
    /// Audible warnings spread along visible links between members of the
    /// same pack. Everyone receives the original expiry, even the last relay.
    pub(in crate::world) fn rally_packs(
        &mut self,
        source: Point,
        now: u64,
        heard: impl Fn(Point) -> u8,
    ) {
        let mut pending = VecDeque::new();
        let mut packmates = Vec::new();
        let mut informed = vec![false; self.zombies.len()];
        for (i, actor) in self.zombies.iter().enumerate() {
            let Some(d) = self.monster_definition(actor.kind) else {
                continue;
            };
            if !pack(d)
                || actor.attitude(self.player) != MonsterAttitude::Attack
                || d.flags.contains("IMMOBILE")
                || actor.disabled_until() > now
            {
                continue;
            }
            let deaf = actor.deafened(now);
            packmates.push((i, d));
            if d.flags.contains("HEARS")
                && !deaf
                && heard(actor.position)
                    >= if d.flags.contains("GOODHEARING") {
                        20
                    } else {
                        40
                    }
            {
                informed[i] = true;
                pending.push_back((i, d));
            }
        }
        while let Some((i, d)) = pending.pop_front() {
            let p = self.zombies[i].position;
            self.zombies[i].timers.rally =
                (p != source).then_some((source, now.saturating_add(RALLY)));
            for &(j, other) in &packmates {
                let q = self.zombies[j].position;
                if !informed[j]
                    && !self.zombies[j].deafened(now)
                    && distance(p, q) <= 6
                    && allies(d, other)
                    && self.sees(p, q)
                {
                    informed[j] = true;
                    pending.push_back((j, other));
                }
            }
        }
    }

    pub(in crate::world) fn can_use_special(
        &self,
        index: usize,
        kind: SpecialAttack,
        range: u16,
        now: u64,
        def: &MonsterDefinition,
    ) -> bool {
        let actor = &self.zombies[index];
        if !self.sees_survivor(actor, now) {
            return false;
        }
        match kind {
            SpecialAttack::ShriekAlert => range <= 15,
            SpecialAttack::Howl | SpecialAttack::Rattle => range <= 4,
            SpecialAttack::SpitSap => range <= 12,
            SpecialAttack::AcidAccurate => (2..=10).contains(&range),
            SpecialAttack::Acid if self.traces_monster_projectile(kind) => {
                // BN map::clear_path also refuses a step between the walls
                // of a turned vehicle, except the step onto the target.
                let mut before = actor.position;
                range <= 10
                    && actor.position.line_to(self.player).all(|p| {
                        let from = std::mem::replace(&mut before, p);
                        p == self.player
                            || self.map.standing_cost(p).is_some()
                                && !self.vehicle_obstacle(p)
                                && self.vehicle_corner(from, p).is_none()
                    })
            }
            SpecialAttack::Acid => {
                range <= 10
                    && actor.position.line_to(self.player).all(|p| {
                        self.map.standing_cost(p).is_some()
                            && self.npc_at(p).is_none()
                            && self.vehicle_at(p).is_none()
                            && !self.zombies.iter().any(|m| {
                                m.position == p
                                    && !(self.native_companions_enabled()
                                        && p == self.player
                                        && self.ridden_slot() == Some(m.spawn_index))
                            })
                    })
            }
            SpecialAttack::AcidBarf => range == 1,
            SpecialAttack::Smash => {
                range == 1
                    && self.boarded_vehicle().is_none()
                    && (!def.tactics.smash_requires_grab || self.grip_met(index, now))
            }
            _ => false,
        }
    }

    /// Move the survivor along `way` until something is in the way. Returns
    /// how many squares were left and whether a wall ended it.
    pub(in crate::world) fn drag_survivor(&mut self, way: &[Point]) -> (usize, bool) {
        if self.boarded_vehicle().is_some() {
            return (0, false);
        }
        self.reset_aim();
        self.running = false;
        self.stop_haul();
        let old = self.player;
        let mut left = (0, false);
        for (i, &to) in way.iter().enumerate() {
            let wall = self.map.step_cost(self.player, to, self.distance).is_none();
            if wall
                || !self.free_square(to)
                || self
                    .map
                    .at(to)
                    .is_some_and(|c| c.terrain.flags.contains("DEEP_WATER"))
            {
                left = (way.len() - i, wall);
                break;
            }
            self.release_mount();
            self.player = to;
            self.enter_player_web();
        }
        if old != self.player {
            for actor in &mut self.zombies {
                actor.timers.release_grip();
            }
            self.rider_scent(old);
            self.enter_water();
            self.refresh_senses();
        }
        left
    }

    pub(in crate::world) fn knock_player_back(&mut self, from: Point, strength: u16) {
        if self.in_wave(crate::world::gates::COMBAT_UNCANNY_ATTACKS) {
            if self.current_bonuses().throw_immune {
                return;
            }
            if strength > 0 {
                self.stop_haul();
            }
            let by = self
                .zombies
                .iter()
                .find(|m| m.position == from)
                .map_or_else(
                    || crate::world::combat::Combatant::Monster(String::new()),
                    |m| crate::world::combat::Combatant::Monster(m.kind.id().to_owned()),
                );
            let dx = i32::from(self.player.x) - i32::from(from.x);
            let dy = i32::from(self.player.y) - i32::from(from.y);
            let throw = crate::world::combat::Throw {
                course: crate::world::combat::Course::toward(dx, dy),
                twice_velocity: u32::from(strength) * 2,
                now: self.elapsed_moves,
                by,
                credit: crate::world::death::KillCredit::Other,
            };
            let mut blasts = crate::world::ranged::BlastQueue::default();
            self.hurl(crate::world::combat::Target::Player, throw, &mut blasts);
            blasts.resolve(self);
            return;
        }
        if self.current_bonuses().throw_immune || self.boarded_vehicle().is_some() {
            return;
        }
        let Some(dir) = Direction::ALL
            .into_iter()
            .find(|&d| from.neighbor(d) == Some(self.player))
        else {
            return;
        };
        self.reset_aim();
        self.running = false;
        // BN's fling ends in an impact, also against a wall that stops the
        // survivor at once, and an impact ends a haul.
        if strength > 0 {
            self.stop_haul();
        }
        let old = self.player;
        for _ in 0..strength.div_ceil(35).min(4) {
            let Some(to) = self.player.neighbor(dir) else {
                break;
            };
            if self.map.step_cost(self.player, to, self.distance).is_none()
                || self.npc_at(to).is_some()
                || self.vehicle_at(to).is_some()
                || self.zombies.iter().any(|z| z.position == to)
                || self
                    .map
                    .at(to)
                    .is_some_and(|c| c.terrain.flags.contains("DEEP_WATER"))
            {
                break;
            }
            self.release_mount();
            self.player = to;
            self.enter_player_web();
        }
        if old != self.player {
            for actor in &mut self.zombies {
                actor.timers.release_grip();
            }
            self.rider_scent(old);
            self.enter_water();
            self.refresh_senses();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::checkout, MapSpec, Survivor, Wave};
    use serde_json::json;

    /// A blow that throws the survivor into a wall does not move him, and yet
    /// ends a haul, as BN's impact does.
    #[test]
    fn a_fling_against_a_wall_ends_a_haul() {
        let data = checkout::data();
        let spec: MapSpec = serde_json::from_value(
            json!({"rows":["#.."],"fill_ter":"t_floor","terrain":{"#":"t_wall"}}),
        )
        .unwrap();
        let here = Point { x: 1, y: 0 };
        let mut w = World::new(spec.build(data).unwrap(), here).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_manual_pickup(true);
        let rock = data.item_kind("rock").unwrap();
        w.place_ground_stack(here, rock, 1).unwrap();
        assert!(w.toggle_haul().unwrap());
        w.knock_player_back(Point { x: 2, y: 0 }, 40);
        assert_eq!(w.player(), here);
        assert!(!w.hauling());
        assert!(w.haul_report().unwrap().stopped);
    }

    /// A game saved right after a brute has thrown the survivor did not open
    /// again, because the check of the flight knew only mechs and tendrils.
    /// Throw the survivor over open floor and open the save. A path that is
    /// longer than any throw still has to be refused.
    #[test]
    fn a_save_opens_right_after_a_throw() {
        let data = checkout::data();
        let make = || {
            let spec: MapSpec =
                serde_json::from_value(json!({"rows": [".".repeat(60)], "fill_ter": "t_floor"}))
                    .unwrap();
            let mut w = World::new(spec.build(data).unwrap(), Point { x: 2, y: 0 }).unwrap();
            w.set_survivor(Survivor::new(data)).unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w.spawn_monster(Point { x: 1, y: 0 }, "mon_zombie_brute")
                .unwrap();
            w
        };
        let mut w = make();
        w.knock_player_back(Point { x: 1, y: 0 }, 20);
        assert!(w.player().x > 2);
        let snap = w.snapshot().unwrap();
        let mut copy = make();
        copy.restore_snapshot(&snap, |_| unreachable!()).unwrap();
        assert_eq!(copy.player(), w.player());
        assert_eq!(copy.combat_report(), w.combat_report());

        let log = w.combat_state().report.as_mut().unwrap();
        let trail = log.attacks[0].trajectory.as_mut().unwrap();
        trail.path = (3..=54).map(|x| Point { x, y: 0 }).collect();
        trail.landing = Point { x: 54, y: 0 };
        let snap = w.snapshot().unwrap();
        assert!(make().restore_snapshot(&snap, |_| unreachable!()).is_err());
    }

    /// What: `knock_player_back` does not move a survivor who is boarded in a
    /// vehicle. Why: Pass 2 `#319` P1-1(a) (`knock_player_back` could displace
    /// `self.player` off `boarded_vehicle`). How: board a bicycle, call
    /// `knock_player_back`, verify unchanged position and boarded state, and
    /// restore the snapshot.
    #[test]
    fn knock_player_back_leaves_boarded_driver_in_vehicle() {
        let data = checkout::data();
        let make = || {
            let spec: MapSpec = serde_json::from_value(
                json!({"rows": [".....", ".....", "....."], "fill_ter": "t_floor"}),
            )
            .unwrap();
            let mut w = World::new(spec.build(data).unwrap(), Point { x: 2, y: 0 }).unwrap();
            w.set_survivor(Survivor::new(data)).unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            w.enable_vehicles(data.vehicle_catalog().unwrap(), crate::Calendar::default())
                .unwrap();
            w.spawn_vehicle("bicycle", Point { x: 2, y: 1 }, Direction::East, 0)
                .unwrap();
            w
        };
        let mut w = make();
        w.vehicle_action(1, crate::vehicles::VehicleAction::Board)
            .unwrap();
        assert_eq!(w.player(), Point { x: 2, y: 1 });
        w.knock_player_back(Point { x: 3, y: 1 }, 100);
        assert_eq!(w.player(), Point { x: 2, y: 1 });
        assert!(w.boarded_vehicle().is_some());
        let snap = w.snapshot().unwrap();
        make().restore_snapshot(&snap, |_| unreachable!()).unwrap();
    }
}
