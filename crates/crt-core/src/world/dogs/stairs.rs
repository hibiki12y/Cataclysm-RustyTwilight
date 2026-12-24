//! A lead spans the two ends of a staircase. The animal keeps its own
//! movement credit and remains on its original floor until it steps across.
use super::{Monster, World};
use crate::{
    overmap::{levels::closest, Vertical},
    world::zones::Zone,
    Distance, Point,
};
use anyhow::{ensure, Result};
use std::sync::Arc;

impl World<'_> {
    pub fn enable_native_pet_stairs(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0 && self.pet_storage && !self.pet_stairs,
            "pet stair travel requires a new native campaign with storage"
        );
        self.pet_stairs = true;
        Ok(())
    }

    pub fn native_pet_stairs_enabled(&self) -> bool {
        self.pet_stairs
    }

    /// BN's rl_dist includes the difference of one level. A dog just
    /// beside the lower stair waits while the owner stands on the upper one.
    fn stair_pet_distance(&self, p: Point) -> u16 {
        let dx = p.x.abs_diff(self.player.x);
        let dy = p.y.abs_diff(self.player.y);
        match self.distance {
            Distance::Square => dx.max(dy).max(1),
            Distance::Circular => f64::from(dx).hypot(f64::from(dy)).hypot(1.0).round() as u16,
        }
    }

    fn lead_floors(&self) -> impl Iterator<Item = (&str, Vertical)> {
        let active = self.map.native.as_ref().map(|n| n.origin);
        self.zones.parked.iter().filter_map(move |(id, z)| {
            let origin = z.map.native.as_ref()?.origin;
            let current = active?;
            if origin[..2] != current[..2] || origin[2].abs_diff(current[2]) != 1 {
                return None;
            }
            let dir = if origin[2] < current[2] {
                Vertical::Up
            } else {
                Vertical::Down
            };
            z.monsters
                .iter()
                .any(|m| m.leash_state().leading && !m.leash_state().tied)
                .then_some((id.as_str(), dir))
        })
    }

    pub(in crate::world) fn has_parked_lead(&self) -> bool {
        self.pet_stairs && self.lead_floors().next().is_some()
    }

    /// Match the player's stair search. Use the departure stair while
    /// approaching it, or the animal's own square after it gets there.
    fn pet_passage(
        &self,
        z: &Zone<'_>,
        animal: &Monster<'_>,
        dir: Vertical,
    ) -> Option<(Point, Point)> {
        let at = animal.position;
        let start = if z.map.at(at).is_some_and(|c| dir.available(c)) {
            at
        } else {
            z.player
        };
        let exit = closest(&z.map, start, dir, self.distance)
            .or_else(|| closest(&z.map, at, dir, self.distance))?;
        let entry = closest(&self.map, exit, dir.opposite(), self.distance)?;
        Some((exit, entry))
    }

    /// Move along an actual path on the departure floor, then pay for
    /// the separate vertical step only when its destination is vacant.
    fn walk_pet_to_stair(
        &self,
        id: &str,
        z: &mut Zone<'_>,
        i: usize,
        dir: Vertical,
    ) -> Option<Point> {
        let passage = self.pet_passage(z, &z.monsters[i], dir);
        loop {
            let pet = &z.monsters[i];
            let from = pet.position;
            let distance = self.stair_pet_distance(from);
            if distance <= 1 {
                z.monsters[i].credit = 0;
                return None;
            }
            let step = passage.and_then(|(exit, entry)| {
                if from == exit {
                    if !self.can_enter_passage(self.active_zone(), entry, pet)
                        || self.hazard_fields_enabled() && self.avoids_field(pet, entry)
                    {
                        return None;
                    }
                    let cost = self.distance.cost(
                        z.map.standing_cost(from)?,
                        self.map.standing_cost(entry)?,
                        false,
                    );
                    Some((entry, cost, true))
                } else {
                    let (next, cost) = self.approach_exit(id, z, i, exit)?;
                    Some((next, cost, false))
                }
            });
            let Some((next, cost, crossing)) = step else {
                z.monsters[i].credit = 0;
                z.monsters[i].release_distant_lead(distance);
                return None;
            };
            let remaining = if crossing {
                self.distance_to(next, self.player)
            } else {
                self.stair_pet_distance(next)
            };
            let cost = self.led_approach_cost(pet, distance, remaining, cost);
            let pet = &mut z.monsters[i];
            if !pet.spend(cost) {
                return None;
            }
            pet.release_distant_lead(remaining);
            if crossing {
                return Some(next);
            }
            // The parked player position is a vacant fallback used by the
            // snapshot validator, never a second player blocking the stairs.
            if z.player == next {
                z.player = from;
            }
            pet.position = next;
            if !pet.leash_state().leading {
                pet.credit = 0;
                return None;
            }
        }
    }
}

impl<'a> World<'a> {
    pub(in crate::world) fn advance_pet_stairs(&mut self, start: u64, now: u64) {
        let floors = self
            .lead_floors()
            .map(|(id, dir)| (id.to_owned(), dir))
            .collect::<Vec<_>>();
        for (id, dir) in floors {
            let mut parked = self.zones.parked.remove(&id).expect("adjacent floor");
            let z = Arc::make_mut(&mut parked);
            let mut arrivals = Vec::new();
            let mut index = 0;
            while index < z.monsters.len() {
                let pet = &z.monsters[index];
                if !pet.leash_state().leading
                    || self.animal_follows_at(pet, now) != Some(true)
                    || self.vehicle_in_zone(&id, pet.position).is_some()
                {
                    index += 1;
                    continue;
                }
                let from = start.max(pet.disabled_until());
                let speed = self.travel_speed(pet, from, pet.spell_speed(self.map.catalog()));
                let elapsed = now - from;
                z.monsters[index].earn_moves(elapsed * u64::from(speed));
                let Some(entry) = self.walk_pet_to_stair(&id, z, index, dir) else {
                    index += 1;
                    continue;
                };
                let mut animal = z.monsters.remove(index);
                let old_slot = animal.spawn_index;
                let credit = animal.credit;
                let target = self.active_zone().to_owned();
                self.lifecycle
                    .as_mut()
                    .expect("enabled pet migration")
                    .migrate(&id, &target, &mut animal);
                self.move_drop_state(&id, old_slot, &target, animal.spawn_index);
                animal.position = entry;
                animal.credit = credit;
                let at = self
                    .zombies
                    .partition_point(|other| other.spawn_index < animal.spawn_index);
                arrivals.push(animal.spawn_index);
                self.zombies.insert(at, animal);
            }
            self.zones.parked.insert(id, parked);
            for slot in arrivals {
                if let Ok(i) = self.zombies.binary_search_by_key(&slot, |m| m.spawn_index) {
                    self.on_monster_trap(i, now);
                    if self.hp == 0 {
                        return;
                    }
                    if let Ok(i) = self.zombies.binary_search_by_key(&slot, |m| m.spawn_index) {
                        self.act(i, now);
                    }
                }
            }
        }
    }
}
