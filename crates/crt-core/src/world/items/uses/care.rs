//! The uses that a front end runs through their own calls (`use_towel`,
//! `use_dive_tank` and so on). Here the use menu learns why one of them
//! cannot run now.

use super::{ItemUse, UseDenial};
use crate::world::World;
use crate::Direction;

/// The slot of the row that wipes a camera, past those of the other rows.
pub const CAMERA_WIPE_SLOT: usize = 48;

/// Actions whose use is not an [`World::attempt`] on a copy of the world.
pub(super) fn is_care(action: &str) -> bool {
    matches!(
        action,
        "TOWEL" | "DIVE_TANK" | "OXYGEN_BOTTLE" | "BLOOD_DRAW" | "PETFOOD"
    )
}

impl<'a> World<'a> {
    /// Whether a person who would take food stands beside the survivor.
    pub(super) fn resident_beside(&self) -> bool {
        Direction::ALL.iter().any(|&dir| {
            let at = self.player.neighbor(dir);
            at.and_then(|at| self.npc_at(at))
                .is_some_and(|npc| !npc.hostile)
        })
    }

    /// BN's camera menu can wipe the storage of a camera that holds photographs.
    pub(super) fn camera_wipe_rows(&self) -> Vec<ItemUse<'a>> {
        let carried = self.items.batches().filter(|(_, b)| b.position.is_none());
        carried
            .filter(|&(id, _)| !self.camera_photos(id).is_empty())
            .filter_map(|(id, batch)| {
                let uses = self.uses_of(batch.kind)?.values();
                let (slot, action) = uses.enumerate().find(|(_, a)| a.action == "CAMERA")?;
                self.use_rule(action)?;
                Some(ItemUse {
                    item: id,
                    kind: batch.kind,
                    count: batch.count,
                    equipped: self.items.equipped(id),
                    slot: CAMERA_WIPE_SLOT + slot,
                    action,
                    label: "Wipe storage",
                    denial: None,
                    one_way: false,
                })
            })
            .collect()
    }

    pub(super) fn care_denial(&self, id: u64, action: &str) -> Option<UseDenial> {
        let item = self.instance(id)?;
        let def = self.item_definition(item.kind)?;
        match action {
            // BN gives a soiled towel the WET flag until its next turn.
            "TOWEL" => (def.flags.contains("WET")
                || def.id == "towel_wet"
                || def.id == "towel_soiled" && self.item_counter(id).is_some())
            .then_some(UseDenial::TooWet),
            "DIVE_TANK" if !self.worn_armor_ids().any(|worn| worn == id) => {
                Some(UseDenial::NotWorn)
            }
            "DIVE_TANK" => (!def.id.ends_with("_on") && self.tool_charges(id).unwrap_or(0) == 0)
                .then_some(UseDenial::Empty),
            "OXYGEN_BOTTLE" => (self.tool_charges(id).unwrap_or(0) < def.charges_per_use.max(1))
                .then_some(UseDenial::Empty),
            "BLOOD_DRAW" if self.is_riding() => Some(UseDenial::Mounted),
            "BLOOD_DRAW" => self.contents(id).is_some().then_some(UseDenial::Full),
            "PETFOOD" => self.is_riding().then_some(UseDenial::Mounted),
            _ => None,
        }
    }
}
