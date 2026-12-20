//! A rescue dog can follow a visible survivor without a whistle. The
//! whistle only toggles whether friendly animals engage nearby threats.
mod armor;
pub(super) use armor::ArmorChange;
pub use armor::{PetArmorAction, PetArmorState};
mod bags;
mod feeding;
mod followers;
pub(super) use bags::BagChange;
pub use bags::{
    PetBagAction, PetBagItem, PetBagSlot, PetBagState, PetStashActivity, PetStashChoice,
    PetStashEntry, PetStashPlan, PetStashReport,
};
pub(super) use bags::{StashRules, StashSource};
pub(super) use feeding::{BondChange, FeedingRules};
pub use feeding::{PetBond, PetFeeding, PetFeedingOutcome};
mod leash;
mod orders;
mod play;
mod push;
pub(super) use play::{NativePlay, PlayRules, PlayTask};
pub use play::{PetPlayPreview, PetPlayReport};
mod stairs;
mod training;
use super::{Monster, World, MOVES_PER_TURN};
use crate::{Distance, MonsterAttitude, Point};
use anyhow::{ensure, Result};
pub use leash::{LeashAction, LeashState};
pub use training::{PetTrainingPreview, PetTrainingReport};
pub(super) use training::{TrainingChange, TrainingRules};

impl Monster<'_> {
    pub(super) fn friendly_animal(&self) -> bool {
        self.is_rescue_dog()
            || self.native.as_ref().is_some_and(|m| m.mood.friendly)
            || self.tamed_by_feeding()
            || self.mission_pet.is_some()
            || self.summon.as_ref().is_some_and(|s| s.friendly())
    }

    pub(super) fn responds_to_whistle(&self) -> bool {
        self.friendly_animal()
            && self
                .definition
                .is_some_and(|d| d.flags.contains("DOGFOOD") || d.flags.contains("DOG_WHISTLE"))
    }

    /// The effect toggled by iuse::dog_whistle persists when the animal
    /// changes maps. Docile animals can still follow their owner.
    pub fn is_docile(&self) -> bool {
        self.timers.docile
    }
}

fn whistle(animals: &mut [Monster<'_>]) -> usize {
    let mut count = 0;
    for actor in animals.iter_mut().filter(|a| a.responds_to_whistle()) {
        actor.timers.docile = !actor.timers.docile;
        count += 1;
    }
    count
}

impl World<'_> {
    /// Older campaigns keep stationary friendly animals and inert whistles.
    pub fn enable_native_rescue_dogs(&mut self) -> Result<()> {
        ensure!(
            !self.rescue_dogs && self.elapsed_moves == 0,
            "prepare dog movement before playing"
        );
        self.rescue_dogs = true;
        Ok(())
    }

    pub fn can_blow_dog_whistle(&self, id: u64) -> bool {
        self.rescue_dogs
            && self.hp > 0
            && self.oxygen().is_none()
            && self
                .instance(id)
                .filter(|it| it.position.is_none())
                .and_then(|it| self.item_definition(it.kind))
                .is_some_and(|d| d.use_actions.contains("DOG_WHISTLE") && d.charges_per_use == 0)
    }

    /// Both ordinary and wooden whistles are reusable and cost no time.
    /// BN checks every active creature without a line-of-sight test.
    /// Its reality bubble includes the other floors in the same column.
    pub fn blow_dog_whistle(&mut self, id: u64) -> Result<usize> {
        ensure!(self.can_blow_dog_whistle(id), "cannot use dog whistle");
        let mut affected = whistle(&mut self.zombies);
        if self.animal_followers {
            if let Some([x, y, _]) = self.map.native.as_ref().map(|n| n.origin) {
                for floor in self.zones.parked.values_mut() {
                    if floor
                        .map
                        .native
                        .as_ref()
                        .is_some_and(|n| n.origin[..2] == [x, y])
                        && floor.monsters.iter().any(Monster::responds_to_whistle)
                    {
                        affected += whistle(&mut std::sync::Arc::make_mut(floor).monsters);
                    }
                }
            }
        }
        Ok(affected)
    }

    pub(super) fn rescue_dog_follows(&self, uid: i32, dog: &Monster<'_>) -> bool {
        if self.animal_followers {
            return uid > 0 && self.native_animal_following(dog) == Some(true);
        }
        self.rescue_dogs
            && uid > 0
            && dog.friendly_animal()
            && !dog.native.as_ref().is_some_and(|r| r.stay || r.tied)
            && !dog.definition.is_some_and(|d| {
                d.flags.contains("PET_WONT_FOLLOW") || d.flags.contains("IMMOBILE")
            })
    }

    fn dog_threat(&self, index: usize) -> Option<usize> {
        let dog = &self.zombies[index];
        if dog.is_docile() {
            return None;
        }
        let from = dog.position;
        let gap = |p: Point| from.x.abs_diff(p.x).max(from.y.abs_diff(p.y));
        self.zombies
            .iter()
            .enumerate()
            .filter(|(_, actor)| {
                actor.attitude(self.player) == MonsterAttitude::Attack
                    && gap(actor.position) <= 8
                    && self.sees(from, actor.position)
            })
            .min_by_key(|(_, actor)| gap(actor.position))
            .map(|(i, _)| i)
    }

    /// Reuse the monster's normal speed, path costs, trap handling and
    /// short destination memory. Return true if it spent an action.
    pub(super) fn advance_rescue_dog(&mut self, index: usize, now: u64) -> bool {
        let dog = &self.zombies[index];
        let at = dog.position;
        let dx = u32::from(at.x.abs_diff(self.player.x));
        let dy = u32::from(at.y.abs_diff(self.player.y));
        let outside = match self.distance {
            Distance::Circular => dx * dx + dy * dy >= 7,
            Distance::Square => dx.max(dy) > 2,
        };
        let leading = self.pet_leashes && dog.leash_state().leading;
        let threat = self.dog_threat(index).filter(|&i| {
            !leading
                || self.distance_to(at, self.player) <= 5
                    && self.distance_to(self.player, self.zombies[i].position) < 2
        });
        let goal = if let Some(i) = threat {
            let enemy = self.zombies[i].position;
            if at.x.abs_diff(enemy.x).max(at.y.abs_diff(enemy.y)) <= 1 {
                let stats = dog.melee_stats();
                if !self.zombies[index].spend(u32::from(stats.attack_cost).max(1)) {
                    return false;
                }
                let damage = self.roll_melee_dice(stats);
                if self.zombies[i].hp <= damage {
                    self.kill_monster(i);
                } else {
                    self.zombies[i].hp -= damage;
                }
                return true;
            }
            Some((enemy, now))
        } else if leading {
            (self.distance_to(at, self.player) > 1).then_some((self.player, now))
        } else if outside && self.sees_survivor(dog, now) {
            Some((
                self.player,
                now.saturating_add(5 * u64::from(MOVES_PER_TURN)),
            ))
        } else {
            dog.last_seen.filter(|&(p, until)| {
                now <= until && p != at && (p != self.player || dx.max(dy) > 1)
            })
        };
        self.zombies[index].last_seen = goal;
        if let Some((target, _)) = goal {
            if let Some((next, cost)) = self.pursuit_step(&self.zombies[index], target) {
                let cost = if leading {
                    self.led_step_cost(&self.zombies[index], next, cost)
                } else {
                    cost
                };
                if !self.zombies[index].spend(cost) {
                    return false;
                }
                self.zombies[index].position = next;
                self.on_monster_trap(index, now);
                return true;
            }
        }
        self.zombies[index].last_seen = None;
        self.zombies[index].credit = 0;
        false
    }
}
