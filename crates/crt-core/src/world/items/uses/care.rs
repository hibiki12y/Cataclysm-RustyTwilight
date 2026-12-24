//! The uses that a front end runs through their own calls (`use_towel`,
//! `use_dive_tank` and so on). Here the use menu learns why one of them
//! cannot run now.

use super::UseDenial;
use crate::world::World;

/// Actions whose use is not an [`World::attempt`] on a copy of the world.
pub(super) fn is_care(action: &str) -> bool {
    matches!(action, "TOWEL" | "DIVE_TANK" | "OXYGEN_BOTTLE")
}

impl World<'_> {
    pub(super) fn care_denial(&self, id: u64, action: &str) -> Option<UseDenial> {
        let item = self.instance(id)?;
        let def = self.item_definition(item.kind)?;
        match action {
            // BN gives a soiled towel the WET flag too.
            "TOWEL" => (def.flags.contains("WET")
                || matches!(&*def.id, "towel_wet" | "towel_soiled"))
            .then_some(UseDenial::TooWet),
            "DIVE_TANK" if !self.worn_armor_ids().any(|worn| worn == id) => {
                Some(UseDenial::NotWorn)
            }
            "DIVE_TANK" => (!def.id.ends_with("_on") && self.tool_charges(id).unwrap_or(0) == 0)
                .then_some(UseDenial::Empty),
            "OXYGEN_BOTTLE" => (self.tool_charges(id).unwrap_or(0) < def.charges_per_use.max(1))
                .then_some(UseDenial::Empty),
            _ => None,
        }
    }
}
