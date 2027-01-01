//! The use actions of carried tools that ask for a place, another item or a
//! menu first, and are not in [`super::RULES`]: most of them start a job of
//! the work engine. `devices.rs` has the ones that act at once. BN also gives some of them to every tool with a quality,
//! as `Item_factory::finalize_post` reads the `usages` of
//! `data/json/tool_qualities.json`.
//!
//! Bind a new actor parameter only from the wave that first reads it, as
//! `record_uses` does for the portable cooker. Older saves omit it.

use super::World;
use crate::{Item, ItemDefinition};

/// The actions, in an order that never changes: a recorded choice keeps the
/// place of its action here. New ones go to the end.
pub const TOOL_ACTIONS: &[&str] = &[
    "CROWBAR",
    "HAMMER",
    "HACKSAW",
    "BOLTCUTTERS",
    "OXYTORCH",
    "PICKAXE",
    "JACKHAMMER",
    "DIG",
    "DIG_CHANNEL",
    "FILL_PIT",
    "CLEAR_RUBBLE",
    "MAKEMOUND",
    "CHOP_TREE",
    "CHOP_LOGS",
    "LUMBER",
    "PICK_LOCK",
    "FISH_TRAP",
    "saw_barrel",
    "saw_stock",
    "RADIO_OFF",
    "RADIO_ON",
    "NOISE_EMITTER_OFF",
    "NOISE_EMITTER_ON",
    "DIRECTIONAL_ANTENNA",
    "TELEPORT",
    "PORTAL",
    "VORTEX",
    "CALL_OF_TINDALOS",
    "CAN_GOO",
    "HAND_CRANK",
    "ROBOTCONTROL",
    "VOLTMETER",
    "REPORT_FLUID_GRID_CONNECTIONS",
    "MODIFY_FLUID_GRID_CONNECTIONS",
    "UNFOLD_GENERIC",
    "AUTOCLAVE",
    "GUN_CLEAN",
    "GUN_REPAIR",
    "WATER_PURIFIER",
    "REMOTEVEH",
    "multicooker",
];

/// BN's `usages`: a quality, the least level and the actions that it gives.
/// Those that CRT answers elsewhere or not at all are left out.
const QUALITY_USES: &[(&str, i16, &[&str])] = &[
    ("SAW_W", 2, &["LUMBER", "saw_stock"]),
    ("SAW_M", 2, &["HACKSAW", "saw_barrel"]),
    ("AXE", 1, &["CHOP_TREE", "CHOP_LOGS"]),
    ("AXE", 2, &["LUMBER"]),
    ("DIG", 1, &["MAKEMOUND", "DIG", "FILL_PIT", "DIG_CHANNEL"]),
    ("DIG", 2, &["CLEAR_RUBBLE"]),
    ("PRY", 1, &["CROWBAR"]),
    ("LOCKPICK", 1, &["PICK_LOCK"]),
];

/// One such action of one carried stack.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ToolUse {
    pub item: u64,
    pub kind: Item,
    pub count: u16,
    pub equipped: bool,
    pub action: &'static str,
}

fn own(def: &ItemDefinition, action: &str) -> bool {
    def.use_actions.contains(action) || def.uses.values().any(|used| used.action == action)
}

impl World<'_> {
    /// Whether an item type has this action, by itself or by a quality.
    fn has_tool_action(&self, kind: Item, action: &str) -> bool {
        if self
            .item_definition(kind)
            .is_some_and(|def| own(def, action))
        {
            return true;
        }
        let Ok(recipes) = self.map.catalog().recipe_catalog() else {
            return false;
        };
        QUALITY_USES.iter().any(|&(quality, least, actions)| {
            actions.contains(&action)
                && recipes
                    .quality(self.item_id(kind), quality)
                    .is_some_and(|level| level >= least)
        })
    }

    /// The uses of this file that the carried items have, in the order of the
    /// item ids. Whether one is possible here is only known after its question.
    pub fn tool_uses(&self) -> Vec<ToolUse> {
        if !self.in_wave(super::gates::F_SITE_WORK) || self.hp == 0 {
            return Vec::new();
        }
        let heavy = |item, batch: &crate::world::items::Batch| {
            // Nobody carries an autoclave. BN uses it from the floor.
            self.item_id(batch.kind) == "autoclave" && self.usable_here(item, batch.position)
        };
        self.items
            .batches()
            .filter(|(item, batch)| batch.position.is_none() || heavy(*item, batch))
            .flat_map(|(item, batch)| {
                let has = move |action: &&&str| self.has_tool_action(batch.kind, action);
                let equipped = self.items.equipped(item);
                TOOL_ACTIONS.iter().filter(has).map(move |&action| ToolUse {
                    item,
                    kind: batch.kind,
                    count: batch.count,
                    equipped,
                    action,
                })
            })
            .collect()
    }

    /// The same for one carried item, or None if it has no such action.
    pub fn tool_use(&self, item: u64, action: &str) -> Option<ToolUse> {
        let mut uses = self.tool_uses().into_iter();
        uses.find(|used| used.item == item && used.action == action)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// What: [`QUALITY_USES`] says the same as BN's data. Why: a changed level
    /// or a new action in the JSON must not go unnoticed. How: read every
    /// `usages` list and compare it with the table and the known exceptions.
    #[test]
    fn qualities_give_the_uses_of_bn() {
        // The use menu, the gun and tool mod lists, the vehicle screen and the
        // work menu answer these.
        const ELSEWHERE: [&str; 6] = [
            "inscribe",
            "cauterize",
            "enzlave",
            "flowerpot_collect",
            "REMOVE_ALL_MODS",
            "SIPHON",
        ];
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../data/json/tool_qualities.json"
        );
        let text = std::fs::read_to_string(path).unwrap();
        let rows: Vec<serde_json::Value> = serde_json::from_str(&text).unwrap();
        let mut native = BTreeSet::new();
        for row in &rows {
            for usage in row["usages"].as_array().into_iter().flatten() {
                for action in usage[1].as_array().unwrap() {
                    let action = action.as_str().unwrap();
                    if !ELSEWHERE.contains(&action) {
                        let quality = row["id"].as_str().unwrap().to_owned();
                        native.insert((quality, usage[0].as_i64().unwrap(), action.to_owned()));
                    }
                }
            }
        }
        let ours: BTreeSet<_> = QUALITY_USES
            .iter()
            .flat_map(|&(quality, least, actions)| {
                let row = move |a: &&str| (quality.to_owned(), i64::from(least), (*a).to_owned());
                actions.iter().map(row)
            })
            .collect();
        assert_eq!(ours, native);
        let unique: BTreeSet<_> = TOOL_ACTIONS.iter().collect();
        assert_eq!(unique.len(), TOOL_ACTIONS.len());
        assert!(ours.iter().all(|(_, _, a)| unique.contains(&a.as_str())));
    }
}
