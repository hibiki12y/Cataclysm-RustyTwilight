//! Permanent BN animal gifts have real health, death drops and corpses.
//! Their original definitions and loot are resolved again on load, before
//! restoring the live population. They never occupy a spell summon slot.
use super::super::State;
use super::{Fingerprint, World};
use crate::{Monster, Point, SpawnKind};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub(in crate::world) const PET_SLOT: usize = 1 << 28;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Pet {
    pub at: u64,
    pub giver: u32,
    pub mission: String,
    pub zone: String,
    pub name: String,
    pub kind: String,
}

impl Monster<'_> {
    pub fn pet_name(&self) -> Option<&str> {
        self.mission_pet.as_deref().map(|p| p.name.as_str())
    }
}

impl<'a> World<'a> {
    /// The journal records whether the last report actually placed a pet.
    /// A crowded hand-in can complete without creating the planned animal.
    pub fn last_mission_pet_awarded(&self, giver: u32) -> bool {
        self.community
            .as_ref()
            .and_then(|c| c.state.events.as_ref())
            .and_then(|events| {
                events
                    .history
                    .iter()
                    .rev()
                    .find(|step| step.giver == giver && step.phase == super::Phase::Report)
            })
            .is_some_and(|step| step.pet_zone.is_some())
    }

    fn pet_actor(&self, index: usize, pet: Pet, at: Point) -> Result<Monster<'a>> {
        let data = self.map.catalog();
        let def = data
            .monster_definition(&pet.kind)
            .context("unknown mission animal")?;
        ensure!(
            index < PET_SLOT
                && def.hp > 0
                && def.attack_cost > 0
                && data.spawn_enabled(SpawnKind::Monster, &def.id),
            "invalid mission animal"
        );
        let mut hash = Fingerprint::new();
        hash.record(&(index, &pet))?;
        let seed = hash.finish();
        let mut m = Monster::revived(PET_SLOT + index, at, def);
        m.hp = def.hp;
        m.loot = data.monster_loot(&def.id, seed)?;
        m.held = data.held_loot(def, seed)?;
        m.mission_pet = Some(Box::new(pet));
        Ok(m)
    }
    fn insert_pet(&mut self, animal: Monster<'a>) -> Result<()> {
        let slot = animal.spawn_index;
        let i = self.zombies.partition_point(|m| m.spawn_index < slot);
        ensure!(
            !self.zombies.get(i).is_some_and(|m| m.spawn_index == slot),
            "duplicate pet slot"
        );
        self.zombies.insert(i, animal);
        Ok(())
    }
    pub(super) fn award_pet(&mut self, index: usize, pet: Pet) -> Result<()> {
        let at = self
            .near_free(self.player, 3)
            .context("no free square for the animal")?;
        let animal = self.pet_actor(index, pet, at)?;
        ensure!(
            self.map
                .at(at)
                .is_some_and(|c| animal.definition.expect("resolved").allows_water_depth(c)),
            "animal cannot stand here"
        );
        #[cfg(feature = "lua")]
        self.lua_actor_event(crate::mods::Event::Monster(animal.kind.id(), false))?;
        self.insert_pet(animal)
    }

    pub(in crate::world) fn restore_mission_pets(
        &self,
        saved: Option<&State>,
        zones: &mut BTreeMap<&str, Self>,
    ) -> Result<usize> {
        let Some(events) = saved.and_then(|s| s.events.as_ref()) else {
            return Ok(0);
        };
        let Some(rewards) = &events.rewards else {
            return Ok(0);
        };
        ensure!(
            self.mission_rewards()
                .is_some_and(|r| r.rules == rewards.rules)
                && rewards.pets.len() <= events.history.len(),
            "mission reward rules changed"
        );
        for (i, pet) in rewards.pets.iter().enumerate() {
            let area = zones
                .get_mut(pet.zone.as_str())
                .context("unknown pet origin")?;
            let def = self
                .mission_definition(&pet.mission)
                .context("unknown pet mission")?;
            ensure!(
                pet.at < self.elapsed_moves
                    && def.events.rewards.pet(super::Phase::Report) == Some((&pet.kind, &pet.name)),
                "invalid mission pet"
            );
            let animal = area.pet_actor(i, pet.clone(), area.player)?;
            area.insert_pet(animal)?;
        }
        Ok(rewards.pets.len())
    }
}
