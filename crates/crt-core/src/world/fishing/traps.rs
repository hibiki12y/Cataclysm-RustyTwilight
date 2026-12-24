//! The fish traps that are set. The bait is the charge of the item, so only
//! the place and the time are kept here.

use super::odds;
use crate::{
    gates,
    world::{features::subsystem::Subsystem, World},
    Point, MOVES_PER_TURN,
};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Moves from the moment a trap is set until it has caught.
const WAIT: u64 = odds::TRAP_SECONDS * MOVES_PER_TURN as u64;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Traps {
    /// By the physical id of the item.
    set: BTreeMap<u64, SetTrap>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SetTrap {
    zone: String,
    position: Point,
    due: u64,
}

/// The wait that is left to a trap that BN saved `age` seconds after it was
/// set. A birthday in the future counts as just set, and an old one works with
/// the next second.
fn wait_left(age: i64) -> u64 {
    let left = (odds::TRAP_SECONDS as i64).saturating_sub(age);
    left.clamp(1, odds::TRAP_SECONDS as i64) as u64 * u64::from(MOVES_PER_TURN)
}

impl World<'_> {
    /// Whether the item still lies where it was set, as a trap with bait.
    fn set_bait(&self, id: u64, trap: &SetTrap) -> Option<u32> {
        let (kind, bait) = self.floor_tool(&trap.zone, id, trap.position)?;
        (self.is_fish_trap(kind) && bait > 0).then_some(bait)
    }

    /// Moves until the set trap `id` has caught. None for any other item.
    pub fn fish_trap_left(&self, id: u64) -> Option<u64> {
        let trap = self.features.fish_traps.as_ref()?.set.get(&id)?;
        self.set_bait(id, trap)?;
        Some(trap.due.saturating_sub(self.elapsed_moves))
    }

    /// Remember that the trap `id` on the floor of this map is set now.
    pub(super) fn set_fish_trap(&mut self, id: u64, position: Point) {
        let trap = SetTrap {
            zone: self.active_zone().into(),
            position,
            due: self.elapsed_moves.saturating_add(WAIT),
        };
        let traps = self
            .features
            .fish_traps
            .get_or_insert_with(Default::default);
        traps.set.insert(id, trap);
    }

    /// The traps that a BN save had set on the floor of this map: the square
    /// and the seconds since then.
    pub(in crate::world) fn resume_fish_traps(&mut self, saved: &[(Point, i64)]) {
        if !self.in_wave(gates::ANIMAL_FISHING) {
            return;
        }
        for &(position, age) in saved {
            let set = self.features.fish_traps.as_ref();
            // One record takes one trap with bait that waits for none yet.
            let found = self.items.batches().find_map(|(first, batch)| {
                if batch.position != Some(position) || !self.is_fish_trap(batch.kind) {
                    return None;
                }
                (first..first + u64::from(batch.units())).find(|&id| {
                    !set.is_some_and(|traps| traps.set.contains_key(&id))
                        && self
                            .floor_tool(self.active_zone(), id, position)
                            .is_some_and(|(_, bait)| bait > 0)
                })
            });
            if let Some(id) = found {
                self.resume_fish_trap(id, position, age);
            }
        }
    }

    /// Go on with a trap that a BN save had set `age` seconds ago, on the floor
    /// of this map.
    fn resume_fish_trap(&mut self, id: u64, position: Point, age: i64) {
        let zone = self.active_zone().to_owned();
        self.set_fish_trap(id, position);
        let due = self.elapsed_moves.saturating_add(wait_left(age));
        if let Some(trap) = self
            .features
            .fish_traps
            .as_mut()
            .and_then(|traps| traps.set.get_mut(&id))
        {
            (trap.zone, trap.due) = (zone, due);
        }
    }

    /// BN's processing of a trap that is old enough.
    fn haul(&mut self, id: u64, trap: &SetTrap, bait: u32) {
        let Some(map) = self.zone_map(&trap.zone) else {
            return;
        };
        // Water that is gone leaves the bait in the trap.
        if !super::fishable(map, trap.position) {
            return;
        }
        let grade = super::grade_at(map, trap.position);
        let survival = self.skill("survival");
        let score = odds::trap_score(grade, bait, survival);
        self.set_floor_charges(&trap.zone, id, 0);
        let mut rolls = self.trap_rolls(id, trap.due);
        let caught = odds::trap_catch(score, &mut rolls);
        if caught == 0 {
            self.practice("survival", 10 + rolls.below(16) as u32, 99);
            return;
        }
        let set_at = trap.due.saturating_sub(WAIT);
        for _ in 0..caught {
            self.practice("survival", 4 + rolls.below(5) as u32, 99);
            let species = super::species(self.map.catalog());
            if species.is_empty() {
                return;
            }
            let kind = species[rolls.below(species.len() as u64) as usize];
            // BN's birthday of the body: at some second of the three hours
            // after the trap was set.
            let second = rolls.below(odds::TRAP_SECONDS + 1);
            let died_at = set_at + second * u64::from(MOVES_PER_TURN);
            // A game that offers traps has the records that a body needs.
            let laid = self.lay_body(&trap.zone, &super::CATCH, kind, trap.position, died_at);
            debug_assert!(laid.is_ok(), "{laid:?}");
        }
    }
}

impl Subsystem for Traps {
    fn wave() -> u16 {
        gates::ANIMAL_FISHING
    }

    fn pass(world: &mut World<'_>, _: u64) {
        let Some(traps) = &world.features.fish_traps else {
            return;
        };
        if world.hp == 0 {
            return;
        }
        // Picked up, burnt or emptied traps are forgotten first.
        let gone: Vec<u64> = traps
            .set
            .iter()
            .filter(|(&id, trap)| world.set_bait(id, trap).is_none())
            .map(|(&id, _)| id)
            .collect();
        let now = world.elapsed_moves;
        let mut due: Vec<(u64, u64)> = traps
            .set
            .iter()
            .filter(|(id, trap)| trap.due <= now && !gone.contains(id))
            .map(|(&id, trap)| (trap.due, id))
            .collect();
        due.sort_unstable();
        if gone.is_empty() && due.is_empty() {
            return;
        }
        let traps = world.features.fish_traps.as_mut().expect("set traps");
        for id in gone {
            traps.set.remove(&id);
        }
        let hauls: Vec<(u64, SetTrap)> = due
            .into_iter()
            .filter_map(|(_, id)| Some((id, traps.set.remove(&id)?)))
            .collect();
        if traps.set.is_empty() {
            world.features.fish_traps = None;
        }
        for (id, trap) in hauls {
            if let Some(bait) = world.set_bait(id, &trap) {
                world.haul(id, &trap, bait);
            }
        }
    }

    fn due(&self) -> Option<u64> {
        self.set.values().map(|trap| trap.due).min()
    }

    fn validate(&self, world: &World<'_>, _: &World<'_>) -> Result<()> {
        ensure!(!self.set.is_empty(), "empty record");
        let now = world.elapsed_moves;
        for (&id, trap) in &self.set {
            let map = world.zone_map(&trap.zone);
            ensure!(
                map.is_some_and(|map| map.at(trap.position).is_some()),
                "a trap outside the visited maps"
            );
            ensure!(world.item_was_issued(id), "a trap without an item");
            ensure!(
                (trap.due > now || world.hp == 0) && trap.due <= now.saturating_add(WAIT),
                "a trap at an impossible time"
            );
            // An action without time can take a trap away before the next
            // step forgets it. What still lies there must be a loaded trap.
            if let Some((kind, bait)) = world.floor_tool(&trap.zone, id, trap.position) {
                ensure!(
                    world.is_fish_trap(kind)
                        && bait <= world.item_definition(kind).map_or(0, |d| d.tool_capacity),
                    "a trap that is none"
                );
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Why: a BN save can hold a running trap of any age. How: the wait that is
    /// left for a new one, an hour old one, a due one and a future birthday.
    #[test]
    fn a_running_trap_of_bn_waits_for_the_rest() {
        assert_eq!(wait_left(0), 1_080_100);
        assert_eq!(wait_left(3_600), 720_100);
        assert_eq!(wait_left(10_800), 100);
        assert_eq!(wait_left(10_801), 100);
        assert_eq!(wait_left(i64::MAX), 100);
        assert_eq!(wait_left(-5), 1_080_100);
        assert_eq!(wait_left(i64::MIN), 1_080_100);
    }
}

#[cfg(test)]
#[path = "traps/import_tests.rs"]
mod import_tests;
