//! BN chooses a house within the closest city before assignment.
//! Only accepted offers create named zombies or friendly rescue dogs.
use super::{is_city, Monster, World, DOG, JOBS, MAX_WAVES, MOTHER, PACK_SIZE, START};
use crate::world::community::QuestStatus;
use anyhow::Result;
use std::collections::BTreeMap;

impl Monster<'_> {
    /// BN sets friendly = -1 on the mission dog without applying pet.
    pub(in crate::world) fn is_rescue_dog(&self) -> bool {
        self.kind.id() == "mon_dog"
            && self.spawn_index.checked_sub(START).is_some_and(|i| {
                i % PACK_SIZE == 0 && JOBS.get(i / (MAX_WAVES * PACK_SIZE)) == Some(&DOG)
            })
    }
}

impl World<'_> {
    /// Bind the imported city choices and BN name before any quest is
    /// accepted. The marker never discloses the house on an open offer.
    pub fn enable_native_city_jobs(
        &mut self,
        sites: BTreeMap<String, [i32; 3]>,
        mother_name: Option<String>,
        seed: u64,
    ) -> Result<()> {
        self.prepare_packs(sites, seed, super::Group::City(mother_name))
    }

    fn active_city_job(&self, uid: i32) -> Option<&str> {
        self.npcs()
            .flat_map(|n| n.quests())
            .find(|q| {
                q.native_uid == Some(uid) && q.status == QuestStatus::Active && is_city(&q.id)
            })
            .map(|q| q.id.as_str())
    }

    /// Resolve the house belonging to this specific active mission.
    pub fn native_city_target(&self, uid: i32) -> Option<[i32; 3]> {
        self.active_city_job(uid)?;
        self.native_animal_target(uid)
    }

    /// Preserve already imported names, including an upgraded zombie.
    pub fn native_mother_name(&self, uid: i32) -> Option<&str> {
        if self.active_city_job(uid)? != MOTHER {
            return None;
        }
        let c = self.community.as_ref()?;
        if c.state.events.as_ref()?.pack_job(uid) == Some(MOTHER) {
            return c.pack_sites.get(MOTHER)?.name.as_deref();
        }
        self.monsters()
            .iter()
            .chain(self.zones.parked.values().flat_map(|z| &z.monsters))
            .find_map(|m| {
                let row = m.native.as_ref()?;
                (row.mission?.0 == uid).then_some(row.name.as_deref()?)
            })
    }

    pub(in crate::world::community) fn city_monster_name(
        &self,
        monster: &Monster<'_>,
    ) -> Option<&str> {
        // Revival ends the original hunt but keeps the actor's display name.
        let (zone, slot) = self.monster_origin(monster);
        self.assigned_leader(MOTHER, zone, slot)?.0.name.as_deref()
    }
}
