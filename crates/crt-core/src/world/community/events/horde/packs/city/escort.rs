//! Move the existing dog through a saved horizontal BN crossing. The
//! lifecycle visitor table keeps its home, original slot and injury history.
use super::{Monster, World, DOG};
use crate::{
    world::community::{distance, NativeTarget},
    Direction, Point,
};
use std::sync::Arc;

impl World<'_> {
    /// A visitor's local ID can change at each boundary. Route both
    /// imported and newly assigned dogs through their original quest tags.
    pub(in crate::world) fn rescue_dog_uid_in(&self, zone: &str, dog: &Monster<'_>) -> Option<i32> {
        if dog.kind.id() != "mon_dog" || self.quest_revival(zone, dog.spawn_index) {
            return None;
        }
        let c = self.community.as_ref()?;
        let (uid, at) = self.animal_tag(&c.state, zone, dog)?;
        let NativeTarget::Animal(origins) = self.target(uid)? else {
            return None;
        };
        (origins.contains(&at) && self.active_city_job(uid) == Some(DOG)).then_some(uid)
    }

    fn dog_at_exit(&self, zone: &str, dog: &Monster<'_>, exit: Point) -> bool {
        if dog.webbed() != 0
            || dog.cannot_act(self.elapsed_moves)
            || dog.stats.speed == 0
            || self.vehicle_in_zone(zone, dog.position).is_some()
        {
            return false;
        }
        match distance(dog.position, exit) {
            1 => true,
            2 => Direction::ALL
                .into_iter()
                .filter_map(|d| dog.position.neighbor(d))
                .any(|p| distance(p, exit) == 1 && self.spawn_square_free(zone, p)),
            _ => false,
        }
    }

    /// Favor the side of the entry lane. Putting the dog directly ahead
    /// would block the next straight step along an otherwise open road.
    fn dog_landing(&self, horizontal: bool) -> Option<Point> {
        Direction::ALL
            .into_iter()
            .filter_map(|dir| self.player.neighbor(dir))
            .filter(|&p| self.npc_square_free(p))
            .min_by_key(|p| {
                if horizontal {
                    (p.x != self.player.x, p.y == self.player.y)
                } else {
                    (p.y != self.player.y, p.x == self.player.x)
                }
            })
    }

    /// Run after NPC followers have reserved their destinations. A blocked
    /// party member waits on the departure map and keeps the same identity.
    pub(in crate::world) fn follow_rescue_dogs(&mut self, old: &str, departure: Point) {
        if !self.advanced_tactics_enabled()
            || !self.lifecycle_enabled()
            || self.boarded_vehicle().is_some()
            || self.is_riding()
        {
            return;
        }
        let Some(src) = self.zones.parked.get(old) else {
            return;
        };
        let (Some([x, y, z]), Some([tx, ty, tz])) = (
            src.map.absolute_position(departure),
            self.map.absolute_position(self.player),
        ) else {
            return;
        };
        if z != tz || !matches!((x.abs_diff(tx), y.abs_diff(ty)), (0, 1) | (1, 0)) {
            return;
        }
        let slots = src
            .monsters
            .iter()
            .filter_map(|dog| {
                let uid = self.rescue_dog_uid_in(old, dog)?;
                (self.rescue_dog_follows(uid, dog) && self.dog_at_exit(old, dog, departure))
                    .then_some(dog.spawn_index)
            })
            .collect::<Vec<_>>();
        for slot in slots {
            let Some(at) = self.dog_landing(x != tx) else {
                break;
            };
            let target = self.active_zone().to_owned();
            let src = Arc::make_mut(self.zones.parked.get_mut(old).expect("previous area"));
            let idx = src
                .monsters
                .binary_search_by_key(&slot, |m| m.spawn_index)
                .expect("departing dog");
            let mut dog = src.monsters.remove(idx);
            self.lifecycle
                .as_mut()
                .expect("creature migration enabled")
                .migrate(old, &target, &mut dog);
            self.move_drop_state(old, slot, &target, dog.spawn_index);
            dog.position = at;
            let index = self
                .zombies
                .partition_point(|m| m.spawn_index < dog.spawn_index);
            self.zombies.insert(index, dog);
            self.on_monster_trap(index, self.elapsed_moves);
        }
    }
}
