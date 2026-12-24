//! What a resident has picked up for a task. The starting gear of a resident
//! and this list explain the items that the resident carries.
use super::features::Feature;
use super::{NpcGear, World};
use anyhow::ensure;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// The ids in the order in which they were picked up.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(transparent)]
pub(super) struct Fetched(Vec<u64>);

pub(super) const FETCHED: Feature = Feature {
    name: "fetched",
    wave: crate::world::gates::UI_LOOT_SORTING,
    check: Some(|case| {
        let Some(Fetched(ids)) = &case.npc.features.fetched else {
            return Ok(());
        };
        let mut seen = BTreeSet::new();
        ensure!(
            case.npc.alive()
                && !ids.is_empty()
                && ids
                    .iter()
                    .all(|&id| { seen.insert(id) && case.world.cargo_item(id).is_some() }),
            "invalid items fetched by a resident"
        );
        Ok(())
    }),
    gear: |npc, gear| {
        if let Some(Fetched(ids)) = &npc.features.fetched {
            gear.carried.extend(ids.iter().copied());
        }
    },
    ..Feature::NONE
};

impl World<'_> {
    /// What the resident fetched and still carries.
    pub(in crate::world) fn fetched_by(&self, npc: u32) -> &[u64] {
        self.npc(npc)
            .and_then(|n| n.features.fetched.as_ref())
            .map_or(&[], |Fetched(ids)| ids)
    }

    /// Hand a resident an item that is already among the stored items.
    pub(in crate::world) fn keep_fetched(&mut self, npc: u32, id: u64) {
        let npc = self.npc_mut(npc);
        npc.gear
            .get_or_insert_with(NpcGear::default)
            .carried
            .push(id);
        npc.features
            .fetched
            .get_or_insert_with(Fetched::default)
            .0
            .push(id);
    }

    /// Take a fetched item away from the resident again. The caller places
    /// or uses it.
    pub(in crate::world) fn take_fetched(&mut self, npc: u32, id: u64) -> bool {
        if !self.fetched_by(npc).contains(&id) {
            return false;
        }
        let npc = self.npc_mut(npc);
        if let Some(Fetched(ids)) = &mut npc.features.fetched {
            ids.retain(|&other| other != id);
            if ids.is_empty() {
                npc.features.fetched = None;
            }
        }
        if let Some(gear) = &mut npc.gear {
            gear.carried.retain(|&other| other != id);
            if gear.ids().next().is_none() {
                npc.gear = None;
            }
        }
        true
    }
}
