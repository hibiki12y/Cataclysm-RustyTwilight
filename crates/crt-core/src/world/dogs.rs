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
pub use feeding::{PetBond, PetFeeding, PetFeedingOutcome, ResidentFeedingOutcome};
mod displace;
mod leash;
mod orders;
mod play;
mod push;
pub(super) use play::{NativePlay, PlayRules, PlayTask};
pub use play::{PetPlayPreview, PetPlayReport};
mod stairs;
mod training;
use super::{Monster, World, MOVES_PER_TURN};
use anyhow::{ensure, Result};
pub use leash::{LeashAction, LeashState};
pub use training::{PetTrainingPreview, PetTrainingReport};
pub(super) use training::{TrainingChange, TrainingRules};

impl Monster<'_> {
    pub(super) fn friendly_animal(&self) -> bool {
        self.is_rescue_dog()
            || self.bn_friendly()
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

    /// The number that saves use for this creature on its map. It stays the
    /// same when others die, unlike the place in `World::monsters`.
    pub fn slot(&self) -> usize {
        self.spawn_index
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
}
